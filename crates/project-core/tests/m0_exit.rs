//! The M0 exit: the shared musical example of docs/development.md as one
//! headless scenario through the public Rust operations, and the separate
//! repeated-section fixture.
//!
//! The answer in bar 2 uses the M0 substitute for the piano: a second part
//! whose two staves share one instrument, using the guitar model that M0
//! provides until S1 adds a piano. Every frame and pitch is a literal worked
//! out by hand. The final event list and the transaction log are the
//! deterministic expectations later adapters can compare with.

use librecompose_project_core::{
    Action, Alteration, Anchor, Capo, ClipId, Command, CommandError, CommandResult, CommandService,
    Dependency, Diagnostic, ElapsedTime, Event, EventId, EventRef, Evidence, Fingering, Fret,
    InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Media,
    Note, NoteId, NoteInput, NoteValue, Occurrence, OperationId, OrdinaryLength, Outcome, Part,
    PartId, PerformancePosition, PlacementChange, Playability, PlaybackEvent, Project, ProjectId,
    ProposalId, Rational, Receipt, Rejection, Request, Revision, SampleRate, Score, SessionId,
    Source, SourceFrame, SourceId, SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber,
    Target, TempoChange, TempoError, TempoMap, TempoMark, Timeline, Track, TrackId, TransactionId,
    Voice, VoiceNumber, VoiceSlot, WrittenValue,
};

const PROJECT: u128 = 0x7006;
const SESSION: u128 = 0x6601;
const GUITAR: u128 = 0x2601;
const GUITAR_STAFF: u128 = 0x3601;
const ANSWER: u128 = 0x2602;
const UPPER: u128 = 0x3602;
const LOWER: u128 = 0x3603;
const G1_EVENT: u128 = 0x4601;
const G1: u128 = 0x5601;
const TRACK: u128 = 0x8601;
const TAKE_SOURCE: u128 = 0x8701;
const LOOP_SOURCE: u128 = 0x8702;

fn rational(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

fn quarters(value: i64) -> PerformancePosition {
    PerformancePosition::new(rational(value, 1))
}

fn bar(number: u128) -> MeasureId {
    MeasureId::new(0x1600 + number).unwrap()
}

fn at(number: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(
        bar(number),
        LocalOffset::new(rational(numerator, denominator)).unwrap(),
    )
}

fn rate(hertz: u32) -> SampleRate {
    SampleRate::new(hertz).unwrap()
}

fn quarter_tempo(per_minute: i64) -> TempoMark {
    TempoMark::quarter(rational(per_minute, 1)).unwrap()
}

fn quarter_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn slot(staff: u128) -> VoiceSlot {
    VoiceSlot::new(StaffId::new(staff).unwrap(), VoiceNumber::new(1).unwrap())
}

fn track_id() -> TrackId {
    TrackId::new(TRACK).unwrap()
}

fn session() -> SessionId {
    SessionId::new(SESSION).unwrap()
}

fn request(expected: Revision, operation: u128, action: Action) -> Request {
    Request {
        project: ProjectId::new(PROJECT).unwrap(),
        session: session(),
        expected,
        operation: OperationId::new(operation).unwrap(),
        action,
    }
}

fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

fn propose(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Propose {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

/// Moves `g1` to a fret of the first string in G major.
fn g1_to_fret(fret: u8) -> Command {
    Command::ChangeFret {
        note: NoteId::new(G1).unwrap(),
        fingering: fingering(1, fret),
        key: KeySignature::new(1).unwrap(),
    }
}

/// Inserts a quarter note entered by fret in `key`.
fn insert(voice: VoiceSlot, position: MeasurePosition, string: u8, fret: u8, key: i8) -> Command {
    Command::InsertNote {
        voice,
        position,
        value: quarter_note(),
        input: NoteInput::Fret {
            fingering: fingering(string, fret),
            key: KeySignature::new(key).unwrap(),
        },
    }
}

fn rest(voice: VoiceSlot, position: MeasurePosition) -> Command {
    Command::InsertRest {
        voice,
        position,
        value: quarter_note(),
    }
}

fn tone(event: EventRef, string: u8, fret: u8, key: i8) -> Command {
    Command::AddChordTone {
        event,
        input: NoteInput::Fret {
            fingering: fingering(string, fret),
            key: KeySignature::new(key).unwrap(),
        },
    }
}

fn add_clip(source: u128, end: u64, anchor: Anchor) -> Command {
    Command::AddClip {
        track: track_id(),
        source: SourceId::new(source).unwrap(),
        range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(end)).unwrap(),
        anchor,
        link: None,
    }
}

/// The playback list at `hertz`, which must place every entry.
fn listed(project: &Project, hertz: u32) -> Vec<PlaybackEvent> {
    let playback = project.playback(rate(hertz)).unwrap();
    assert!(playback.unplaced().is_empty(), "{:?}", playback.unplaced());
    playback.events().to_vec()
}

fn set_tempo(at: PerformancePosition, per_minute: i64) -> Command {
    Command::SetTempo {
        at,
        mark: quarter_tempo(per_minute),
    }
}

fn eight_seconds() -> Anchor {
    Anchor::Elapsed(ElapsedTime::from_seconds(rational(8, 1)))
}

/// Eight bars of 4/4 at 120, then 96 from bar 5. `g1` opens bar 1 on the
/// open first string of a standard guitar in G major. The answer part has
/// two empty staves. An empty audio track waits for a 48 kHz take of 10 s and
/// a 44.1 kHz loop of 2 s.
fn shared_example() -> Project {
    let four = OrdinaryLength::new(rational(4, 1)).unwrap();
    let tempo = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, quarter_tempo(120)),
        TempoChange::new(quarters(16), quarter_tempo(96)),
    ])
    .unwrap();
    let timeline = Timeline::new((1..=8).map(|number| Measure::new(bar(number), four)))
        .unwrap()
        .with_tempo(tempo);
    let g1 = Note::fretted(
        NoteId::new(G1).unwrap(),
        SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
        fingering(1, 0),
    );
    let g1_event = Event::new(
        EventId::new(G1_EVENT).unwrap(),
        at(1, 0, 1),
        quarter_note(),
        g1,
    )
    .unwrap();
    let instrument = || InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    let staff = |id: u128, events: Vec<Event>| {
        Staff::new(
            StaffId::new(id).unwrap(),
            [Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
        )
        .unwrap()
    };
    let guitar = Part::new(
        PartId::new(GUITAR).unwrap(),
        instrument(),
        [staff(GUITAR_STAFF, vec![g1_event])],
    )
    .unwrap();
    let answer = Part::new(
        PartId::new(ANSWER).unwrap(),
        instrument(),
        [staff(UPPER, vec![]), staff(LOWER, vec![])],
    )
    .unwrap();
    let media = Media::new(
        [
            Source::new(SourceId::new(TAKE_SOURCE).unwrap(), rate(48_000), 480_000).unwrap(),
            Source::new(SourceId::new(LOOP_SOURCE).unwrap(), rate(44_100), 88_200).unwrap(),
        ],
        [Track::new(track_id(), []).unwrap()],
    )
    .unwrap();
    Project::with_media(
        ProjectId::new(PROJECT).unwrap(),
        timeline,
        Some(Score::new([guitar, answer]).unwrap()),
        media,
    )
    .unwrap()
}

/// The service, a log of the transactions it committed, and helpers that
/// submit on the current revision.
struct Studio {
    service: CommandService,
    log: Vec<(u128, Revision, &'static str)>,
}

impl Studio {
    fn open() -> Self {
        Self {
            service: CommandService::open(shared_example(), session()),
            log: Vec::new(),
        }
    }

    fn submit(&mut self, operation: u128, action: Action) -> Result<Receipt, CommandError> {
        let current = self.service.revision();
        self.send(operation, request(current, operation, action))
    }

    /// Submits a prepared request and logs what it was accepted as.
    fn send(&mut self, operation: u128, request: Request) -> Result<Receipt, CommandError> {
        let receipt = self.service.submit(request)?;
        let kind = match receipt.outcome {
            Outcome::Unchanged => "unchanged",
            Outcome::Edited { .. } => "edited",
            Outcome::Undone { .. } => "undone",
            Outcome::Redone { .. } => "redone",
            Outcome::Proposed { .. } => "proposed",
            Outcome::Discarded { .. } => "discarded",
        };
        self.log.push((operation, receipt.revision, kind));
        Ok(receipt)
    }

    fn accept(&mut self, operation: u128, action: Action) -> Receipt {
        self.submit(operation, action)
            .unwrap_or_else(|error| panic!("operation {operation} must be accepted: {error:?}"))
    }

    fn propose(
        &mut self,
        operation: u128,
        commands: impl IntoIterator<Item = Command>,
    ) -> ProposalId {
        match self.accept(operation, propose(commands)).outcome {
            Outcome::Proposed { proposal } => proposal,
            other => panic!("expected a proposal, got {other:?}"),
        }
    }

    fn snapshot(&self) -> &Project {
        self.service.snapshot()
    }

    fn frame(&self, at: PerformancePosition, hertz: u32) -> i64 {
        self.snapshot()
            .timeline()
            .tempo()
            .frame(at, rate(hertz))
            .unwrap()
            .get()
    }

    fn listed(&self, hertz: u32) -> Vec<PlaybackEvent> {
        listed(self.snapshot(), hertz)
    }

    fn clips(&self, hertz: u32) -> Vec<(ClipId, i64, i64)> {
        self.listed(hertz)
            .into_iter()
            .filter_map(|entry| match entry {
                PlaybackEvent::Clip {
                    clip, start, end, ..
                } => Some((clip, start.get(), end.get())),
                PlaybackEvent::Attack { .. } => None,
            })
            .collect()
    }

    fn midi(&self, note: NoteId) -> u8 {
        self.snapshot().describe_note(note).unwrap().midi().unwrap()
    }
}

fn start_of(project: &Project, number: u128) -> PerformancePosition {
    project
        .timeline()
        .start_of(Occurrence::new(bar(number), 1).unwrap())
        .unwrap()
}

fn transaction(receipt: &Receipt) -> TransactionId {
    receipt.transaction().expect("a committed change")
}

fn results(receipt: &Receipt) -> &[CommandResult] {
    match &receipt.outcome {
        Outcome::Edited { results, .. } => results,
        other => panic!("expected an edit, got {other:?}"),
    }
}

#[test]
fn the_shared_example_runs_end_to_end() {
    let mut studio = Studio::open();
    let base = studio.snapshot().clone();
    let g1 = NoteId::new(G1).unwrap();

    // The timing reference: bars 5 and 6 and the end, at both rates.
    for (hertz, expected) in [
        (48_000, [384_000, 504_000, 864_000]),
        (44_100, [352_800, 463_050, 793_800]),
    ] {
        let frames = [
            studio.frame(start_of(&base, 5), hertz),
            studio.frame(start_of(&base, 6), hertz),
            studio.frame(base.timeline().end(), hertz),
        ];
        assert_eq!(frames, expected);
    }

    // Two proposals from one base: A at fret 2, B at fret 3.
    let a = studio.propose(1, [g1_to_fret(2)]);
    let b = studio.propose(2, [g1_to_fret(3)]);
    let after = |proposal| {
        let notes = studio.service.proposal(proposal).unwrap().notes();
        let note = notes[0].after.as_ref().unwrap();
        (
            note.note,
            note.written().unwrap(),
            note.midi().unwrap(),
            note.fingering().unwrap(),
        )
    };
    let written = |step, alteration, octave| SpelledPitch::new(step, alteration, octave).unwrap();
    assert_eq!(
        after(a),
        (
            g1,
            written(Step::F, Alteration::Sharp, 5),
            66,
            fingering(1, 2)
        )
    );
    assert_eq!(
        after(b),
        (
            g1,
            written(Step::G, Alteration::Natural, 5),
            67,
            fingering(1, 3)
        )
    );
    assert_eq!(studio.snapshot(), &base);
    assert_eq!(studio.service.revision(), Revision::INITIAL);

    // Approve A once. A lost reply is retried with the same operation.
    let review_a = studio.service.review(a, Evidence::ScoreOnly).unwrap();
    let review_b = studio.service.review(b, Evidence::ScoreOnly).unwrap();
    let approve_a = request(
        Revision::INITIAL,
        3,
        Action::Approve {
            proposal: a,
            review: review_a,
        },
    );
    let approved = studio.send(3, approve_a.clone()).unwrap();
    assert_eq!(approved.revision, Revision::new(1));
    assert_eq!(studio.send(3, approve_a), Ok(approved.clone()));
    assert_eq!(studio.midi(g1), 66);
    // B is stale, and the same operation with other arguments conflicts.
    let approve_b = Action::Approve {
        proposal: b,
        review: review_b,
    };
    assert!(matches!(
        studio.submit(4, approve_b.clone()),
        Err(CommandError::StaleProposal { .. })
    ));
    assert_eq!(
        studio.send(3, request(Revision::new(1), 3, approve_b)),
        Err(CommandError::OperationConflict(
            OperationId::new(3).unwrap()
        ))
    );
    // Undo of exactly A restores E5 and fret 0 at a newer revision.
    studio.accept(5, Action::UndoTransaction(transaction(&approved)));
    assert_eq!(studio.midi(g1), 64);
    assert_eq!(studio.service.revision(), Revision::new(2));

    // A rest at beat 2 and an open chord at beat 3 of bar 1, as one
    // transaction.
    let guitar = slot(GUITAR_STAFF);
    let rest_and_chord = studio.accept(
        6,
        edit([
            rest(guitar, at(1, 1, 1)),
            insert(guitar, at(1, 2, 1), 1, 0, 1),
            tone(EventRef::Inserted(1), 2, 0, 1),
        ]),
    );
    let [
        CommandResult::RestInserted { .. },
        CommandResult::NoteInserted { note: chord_e4, .. },
        CommandResult::ChordToneAdded { note: chord_b3, .. },
    ] = *results(&rest_and_chord)
    else {
        panic!("a rest and a chord must be inserted");
    };
    assert_ne!(chord_e4, chord_b3);
    // A valid note followed by a measure overflow rolls back.
    let held = studio.snapshot().clone();
    assert_eq!(
        studio.submit(
            7,
            edit([
                insert(guitar, at(1, 3, 1), 3, 0, 1),
                insert(guitar, at(1, 7, 2), 3, 0, 1)
            ])
        ),
        Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::MeasureOverflow {
                position: at(1, 7, 2),
                end: LocalOffset::new(rational(9, 2)).unwrap(),
                measure_length: OrdinaryLength::new(rational(4, 1)).unwrap(),
            },
        })
    );
    assert_eq!(studio.snapshot(), &held);
    // A conflicting fingering yields a diagnostic in a preview, which is
    // then discarded.
    let second_voice = Command::InsertNote {
        voice: guitar,
        position: at(1, 3, 1),
        value: quarter_note(),
        input: NoteInput::Fret {
            fingering: fingering(2, 1),
            key: KeySignature::new(1).unwrap(),
        },
    };
    let conflict = studio.propose(8, [second_voice, tone(EventRef::Inserted(0), 2, 3, 1)]);
    assert!(matches!(
        studio.service.proposal(conflict).unwrap().diagnostics(),
        [Diagnostic::StringConflict { .. }]
    ));
    studio.accept(9, Action::Discard { proposal: conflict });

    // The answer in bar 2: C4 and E4 together above C3 on the lower staff.
    let answer = studio.accept(
        10,
        edit([
            insert(slot(UPPER), at(2, 0, 1), 2, 1, 0),
            tone(EventRef::Inserted(0), 1, 0, 0),
            insert(slot(LOWER), at(2, 0, 1), 5, 3, 0),
        ]),
    );
    let [
        CommandResult::NoteInserted { note: c4, .. },
        CommandResult::ChordToneAdded { note: e4, .. },
        CommandResult::NoteInserted { note: c3, .. },
    ] = *results(&answer)
    else {
        panic!("the answer must be inserted");
    };
    assert_eq!(
        [studio.midi(c4), studio.midi(e4), studio.midi(c3)],
        [60, 64, 48]
    );

    // At bar 5 a take anchored at 8 s and a loop anchored at quarter 16,
    // proposed and approved.
    let placing = studio.propose(
        11,
        [
            add_clip(TAKE_SOURCE, 96_000, eight_seconds()),
            add_clip(LOOP_SOURCE, 88_200, Anchor::Beat(quarters(16))),
        ],
    );
    let [
        CommandResult::ClipAdded { clip: take, .. },
        CommandResult::ClipAdded { clip: beat, .. },
    ] = *studio.service.proposal(placing).unwrap().results()
    else {
        panic!("two clips must be reserved");
    };
    let review = studio.service.review(placing, Evidence::Audition).unwrap();
    studio.accept(
        12,
        Action::Approve {
            proposal: placing,
            review,
        },
    );
    assert_eq!(
        studio.clips(48_000),
        [(take, 384_000, 480_000), (beat, 384_000, 480_000)]
    );
    assert_eq!(
        studio.clips(44_100),
        [(take, 352_800, 441_000), (beat, 352_800, 441_000)]
    );

    // Preview the first tempo at 96, beside a competing change at bar 5.
    let slower = studio.propose(13, [set_tempo(PerformancePosition::ORIGIN, 96)]);
    let competing = studio.propose(14, [set_tempo(quarters(16), 100)]);
    let heard = studio
        .service
        .review(competing, Evidence::Audition)
        .unwrap();
    assert_eq!(
        studio.service.proposal(slower).unwrap().placement(),
        [PlacementChange::Tempo {
            from: PerformancePosition::ORIGIN
        }]
    );
    // Before approval the base is intact.
    assert_eq!(
        studio.clips(48_000),
        [(take, 384_000, 480_000), (beat, 384_000, 480_000)]
    );
    // An unrelated manual edit in bar 7.
    let unrelated = studio.accept(15, edit([rest(guitar, at(7, 0, 1))]));
    assert_eq!(
        studio.service.review(slower, Evidence::Audition),
        Err(CommandError::AuditionNotCurrent {
            proposal: slower,
            base: Revision::new(5),
            current: Revision::new(6),
        })
    );
    let review = studio.service.review(slower, Evidence::ScoreOnly).unwrap();
    let approve_tempo = request(
        Revision::new(6),
        16,
        Action::Approve {
            proposal: slower,
            review,
        },
    );
    let retimed = studio.send(16, approve_tempo.clone()).unwrap();
    assert_eq!(studio.send(16, approve_tempo), Ok(retimed.clone()));

    // The take holds 8 s, the loop follows bar 5 to 10 s, neither stretches,
    // and the unrelated rest stays.
    assert_eq!(
        studio.clips(48_000),
        [(take, 384_000, 480_000), (beat, 480_000, 576_000)]
    );
    assert_eq!(
        studio.clips(44_100),
        [(take, 352_800, 441_000), (beat, 441_000, 529_200)]
    );
    assert_eq!(
        studio.frame(start_of(studio.snapshot(), 5), 48_000),
        480_000
    );
    let unrelated_rest = match results(&unrelated) {
        [CommandResult::RestInserted { event }] => *event,
        other => panic!("{other:?}"),
    };
    let bar_seven = studio
        .snapshot()
        .score()
        .unwrap()
        .voice(guitar)
        .unwrap()
        .events();
    assert!(bar_seven.iter().any(|event| event.id() == unrelated_rest));

    // The competing proposal is stale, also after Undo restores the old map.
    let approve_competing = Action::Approve {
        proposal: competing,
        review: heard,
    };
    let stale = Err(CommandError::StaleProposal {
        proposal: competing,
        changed: vec![Dependency::Tempo],
    });
    assert_eq!(studio.submit(17, approve_competing.clone()), stale);
    studio.accept(18, Action::UndoTransaction(transaction(&retimed)));
    assert_eq!(
        studio.clips(48_000),
        [(take, 384_000, 480_000), (beat, 384_000, 480_000)]
    );
    assert_eq!(studio.submit(19, approve_competing), stale);
    studio.accept(20, Action::Redo);
    assert_eq!(
        studio.clips(48_000),
        [(take, 384_000, 480_000), (beat, 480_000, 576_000)]
    );

    // A mixed batch with a valid fret edit and an invalid tempo or clip edit
    // changes neither the music, the timing, the revision nor the stacks.
    let held = studio.snapshot().clone();
    let revision = studio.service.revision();
    let stacks = (
        studio.service.undo_stack().collect::<Vec<_>>(),
        studio.service.redo_stack().collect::<Vec<_>>(),
    );
    assert_eq!(
        studio.submit(21, edit([g1_to_fret(2), set_tempo(quarters(-4), 90)])),
        Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::Tempo(TempoError::MissingOrigin),
        })
    );
    assert_eq!(
        studio.submit(
            22,
            edit([
                g1_to_fret(2),
                add_clip(LOOP_SOURCE, 88_201, eight_seconds())
            ])
        ),
        Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::RangeBeyondSource {
                source: SourceId::new(LOOP_SOURCE).unwrap(),
                end: SourceFrame::new(88_201),
                frames: 88_200,
            },
        })
    );
    assert_eq!(studio.snapshot(), &held);
    assert_eq!(studio.service.revision(), revision);
    assert_eq!(
        studio.snapshot().timeline().tempo(),
        held.timeline().tempo()
    );
    assert_eq!(
        (
            studio.service.undo_stack().collect::<Vec<_>>(),
            studio.service.redo_stack().collect::<Vec<_>>(),
        ),
        stacks
    );

    // The deterministic event list at 48 kHz: 0.625 s per quarter.
    let attack = |note, number, beat, frame| {
        let position = start_of(studio.snapshot(), number)
            .checked_add(rational(beat, 1))
            .unwrap();
        (
            note,
            Occurrence::new(bar(number), 1).unwrap(),
            position,
            frame,
        )
    };
    let expected_attacks = vec![
        attack(g1, 1, 0, 0),
        attack(chord_e4, 1, 2, 60_000),
        attack(chord_b3, 1, 2, 60_000),
        attack(c4, 2, 0, 120_000),
        attack(e4, 2, 0, 120_000),
        attack(c3, 2, 0, 120_000),
    ];
    let entries = studio.listed(48_000);
    let attacks: Vec<_> = entries
        .iter()
        .filter_map(|entry| match entry {
            PlaybackEvent::Attack {
                note,
                occurrence,
                position,
                frame,
                ..
            } => Some((*note, *occurrence, *position, frame.get())),
            PlaybackEvent::Clip { .. } => None,
        })
        .collect();
    assert_eq!(attacks, expected_attacks);
    let starts: Vec<i64> = entries.iter().map(|entry| entry.start().get()).collect();
    assert_eq!(
        starts,
        [
            0, 60_000, 60_000, 120_000, 120_000, 120_000, 384_000, 480_000
        ]
    );

    // The transaction log: one transaction per accepted change.
    assert_eq!(
        studio.log,
        [
            (1, Revision::new(0), "proposed"),
            (2, Revision::new(0), "proposed"),
            (3, Revision::new(1), "edited"),
            (3, Revision::new(1), "edited"),
            (5, Revision::new(2), "undone"),
            (6, Revision::new(3), "edited"),
            (8, Revision::new(3), "proposed"),
            (9, Revision::new(3), "discarded"),
            (10, Revision::new(4), "edited"),
            (11, Revision::new(4), "proposed"),
            (12, Revision::new(5), "edited"),
            (13, Revision::new(5), "proposed"),
            (14, Revision::new(5), "proposed"),
            (15, Revision::new(6), "edited"),
            (16, Revision::new(7), "edited"),
            (16, Revision::new(7), "edited"),
            (18, Revision::new(8), "undone"),
            (20, Revision::new(9), "redone"),
        ]
    );
    assert_eq!(studio.service.undo_stack().len(), 5);
}

#[test]
fn a_repeated_section_plays_its_written_bar_twice_and_its_take_once() {
    let four = OrdinaryLength::new(rational(4, 1)).unwrap();
    let timeline = Timeline::new((1..=4).map(|number| Measure::new(bar(number), four)))
        .unwrap()
        .with_form([1, 2, 3, 4, 1, 2, 3, 4].map(bar))
        .unwrap();
    let g1 = Note::fretted(
        NoteId::new(G1).unwrap(),
        SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
        fingering(1, 0),
    );
    let in_bar_two = Event::new(
        EventId::new(G1_EVENT).unwrap(),
        at(2, 0, 1),
        quarter_note(),
        g1,
    )
    .unwrap();
    let guitar = Part::new(
        PartId::new(GUITAR).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [Staff::new(
            StaffId::new(GUITAR_STAFF).unwrap(),
            [Voice::new(VoiceNumber::new(1).unwrap(), [in_bar_two]).unwrap()],
        )
        .unwrap()],
    )
    .unwrap();
    let media = Media::new(
        [
            Source::new(SourceId::new(TAKE_SOURCE).unwrap(), rate(48_000), 768_000).unwrap(),
            Source::new(SourceId::new(LOOP_SOURCE).unwrap(), rate(48_000), 96_000).unwrap(),
        ],
        [Track::new(track_id(), []).unwrap()],
    )
    .unwrap();
    let start = Project::with_media(
        ProjectId::new(PROJECT).unwrap(),
        timeline,
        Some(Score::new([guitar]).unwrap()),
        media,
    )
    .unwrap();
    let mut service = CommandService::open(start, session());
    let pass = |number, pass| Occurrence::new(bar(number), pass).unwrap();
    let continuous = Command::AddClip {
        track: track_id(),
        source: SourceId::new(TAKE_SOURCE).unwrap(),
        range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(768_000)).unwrap(),
        anchor: Anchor::Elapsed(ElapsedTime::zero()),
        link: None,
    };
    let pass_two = Command::AddClip {
        track: track_id(),
        source: SourceId::new(LOOP_SOURCE).unwrap(),
        range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(96_000)).unwrap(),
        anchor: Anchor::Beat(quarters(20)),
        link: Some(pass(2, 2)),
    };
    let placed = service
        .submit(request(Revision::INITIAL, 1, edit([continuous, pass_two])))
        .unwrap();
    let [
        CommandResult::ClipAdded { clip: take, .. },
        CommandResult::ClipAdded {
            clip: loop_clip, ..
        },
    ] = *results(&placed)
    else {
        panic!("two clips must be added");
    };

    // Written bar 2 sounds at quarters 4 and 20: 2 s and 10 s.
    let entries = listed(service.snapshot(), 48_000);
    let summary: Vec<(i64, Option<u32>, Option<ClipId>)> = entries
        .iter()
        .map(|entry| match entry {
            PlaybackEvent::Attack {
                occurrence, frame, ..
            } => (frame.get(), Some(occurrence.pass()), None),
            PlaybackEvent::Clip { clip, start, .. } => (start.get(), None, Some(*clip)),
        })
        .collect();
    assert_eq!(
        summary,
        [
            (0, None, Some(take)),
            (96_000, Some(1), None),
            (480_000, Some(2), None),
            (480_000, None, Some(loop_clip)),
        ]
    );

    // A one-pass grant cannot change the note both passes share.
    let one_pass = service
        .grant(vec![Target::Occurrences {
            part: PartId::new(GUITAR).unwrap(),
            occurrences: vec![pass(2, 2)],
        }])
        .unwrap();
    assert!(matches!(
        service
            .delegate(one_pass)
            .submit(request(Revision::new(1), 2, propose([g1_to_fret(2)]))),
        Err(CommandError::OutOfScope { .. })
    ));

    // Removing the repeat invalidates the link: it must be resolved first,
    // and the loop keeps its place.
    let once = Command::ChangeForm {
        order: [1, 2, 3, 4].map(bar).to_vec(),
    };
    assert_eq!(
        service.submit(request(Revision::new(1), 3, edit([once.clone()]))),
        Err(CommandError::Rejected {
            command: 0,
            reason: Rejection::LinkedOccurrence {
                clip: loop_clip,
                occurrence: pass(2, 2),
            },
        })
    );
    service
        .submit(request(
            Revision::new(1),
            4,
            edit([Command::UnlinkClip { clip: loop_clip }, once]),
        ))
        .unwrap();
    let entries = listed(service.snapshot(), 48_000);
    let starts: Vec<i64> = entries.iter().map(|entry| entry.start().get()).collect();
    assert_eq!(starts, [0, 96_000, 480_000]);
}
