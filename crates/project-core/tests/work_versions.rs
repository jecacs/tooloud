//! Acceptance tests for AI1 work versions: isolated alternatives that grow in
//! stages, the changes to choose from, their prerequisites, and the selection
//! that becomes an ordinary proposal.
//!
//! Every pitch, position, frame, revision and dependency is a literal worked
//! out by hand.

use librecompose_project_core::{
    Action, Alteration, Anchor, Capo, Change, ChangeId, Clip, ClipId, Command, CommandError,
    CommandResult, CommandService, Dependency, Diagnostic, ElapsedTime, Event, EventId, EventRef,
    Evidence, Fingering, Fret, FrettedInstrument, GrantId, InstrumentAssignment, KeySignature,
    LocalOffset, Measure, MeasureId, MeasureKind, MeasurePosition, Media, Note, NoteId, NoteInput,
    NoteRef, NoteValue, Occurrence, OperationId, OrdinaryLength, Outcome, Part, PartId,
    PerformancePosition, Playability, PlaybackEvent, Project, ProjectId, ProposalId, Rational,
    Receipt, Rejection, Request, RetunePolicy, ReviewId, Revision, SampleRate, Score, SessionId,
    Source, SourceFrame, SourceId, SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber,
    StructureError, Target, TempoChange, TempoMap, TempoMark, Timeline, Track, TrackId,
    TransactionId, Transposition, Tuning, Voice, VoiceNumber, VoiceSlot, WorkDelegate, WorkError,
    WorkRevision, WorkScope, WorkVersion, WorkVersionId, WrittenValue,
};

const PROJECT: u128 = 0x7A01;
const SESSION: u128 = 0x6A01;

const GUITAR: u128 = 0x2A01;
const PIANO: u128 = 0x2A02;
const BASS: u128 = 0x2A03;

const GUITAR_STAFF: u128 = 0x3A01;
const PIANO_UPPER: u128 = 0x3A02;
const PIANO_LOWER: u128 = 0x3A03;
const BASS_STAFF: u128 = 0x3A04;

const G1_EVENT: u128 = 0x4A01;
const CHORD_EVENT: u128 = 0x4A02;
const LOW_EVENT: u128 = 0x4A03;

const G1: u128 = 0x5A01;
const PIANO_C4: u128 = 0x5A02;
const PIANO_E4: u128 = 0x5A03;
const PIANO_C3: u128 = 0x5A04;

const TAKE: u128 = 0x8A01;
const TRACK: u128 = 0x8A02;
const CLIP: u128 = 0x8A03;

fn bar(number: u128) -> MeasureId {
    MeasureId::new(0x1A00 + number).unwrap()
}

fn part(id: u128) -> PartId {
    PartId::new(id).unwrap()
}

fn note(id: u128) -> NoteId {
    NoteId::new(id).unwrap()
}

fn event(id: u128) -> EventId {
    EventId::new(id).unwrap()
}

fn rational(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

fn at(number: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(
        bar(number),
        LocalOffset::new(rational(numerator, denominator)).unwrap(),
    )
}

fn quarters(value: i64) -> PerformancePosition {
    PerformancePosition::new(rational(value, 1))
}

fn slot(staff: u128) -> VoiceSlot {
    VoiceSlot::new(StaffId::new(staff).unwrap(), VoiceNumber::new(1).unwrap())
}

fn cell(staff: u128, number: u128) -> Dependency {
    Dependency::Cell {
        voice: slot(staff),
        measure: bar(number),
    }
}

fn pitch(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, alteration, octave).unwrap()
}

fn natural(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Natural, octave)
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn half() -> WrittenValue {
    WrittenValue::new(NoteValue::Half, 0).unwrap()
}

fn whole() -> WrittenValue {
    WrittenValue::new(NoteValue::Whole, 0).unwrap()
}

fn g_major() -> KeySignature {
    KeySignature::new(1).unwrap()
}

/// Moves a note to a stop, spelled in G major.
fn to_fret(id: NoteId, string: u8, fret: u8) -> Command {
    Command::ChangeFret {
        note: id,
        fingering: fingering(string, fret),
        key: g_major(),
    }
}

/// Inserts a quarter note by its stop.
fn fretted(staff: u128, position: MeasurePosition, string: u8, fret: u8) -> Command {
    Command::InsertNote {
        voice: slot(staff),
        position,
        value: quarter(),
        input: NoteInput::Fret {
            fingering: fingering(string, fret),
            key: g_major(),
        },
    }
}

fn tone(target: EventRef, string: u8, fret: u8) -> Command {
    Command::AddChordTone {
        event: target,
        input: NoteInput::Fret {
            fingering: fingering(string, fret),
            key: g_major(),
        },
    }
}

/// Respells or moves a piano note.
fn to_pitch(id: NoteId, written: SpelledPitch) -> Command {
    Command::ChangeWrittenPitch {
        note: id,
        written,
        string: None,
    }
}

/// The bass C2 of alternative A: MIDI 36 on string 3, fret 3, in bar 3.
fn bass_c2() -> Command {
    bass_c2_at(3)
}

fn bass_c2_at(measure: u128) -> Command {
    fretted(BASS_STAFF, at(measure, 0, 1), 3, 3)
}

fn drop_d() -> Command {
    Command::RetunePart {
        part: part(GUITAR),
        instrument: FrettedInstrument::guitar(
            Tuning::new([
                natural(Step::E, 4),
                natural(Step::B, 3),
                natural(Step::G, 3),
                natural(Step::D, 3),
                natural(Step::A, 2),
                natural(Step::D, 2),
            ])
            .unwrap(),
            Fret::new(22),
            Capo::NONE,
        )
        .unwrap(),
        policy: RetunePolicy::PreserveFrets {
            fallback_key: g_major(),
        },
    }
}

/// Eight bars of 4/4 at 120, then 96 from bar 5, played in `order`.
///
/// `g1` opens bar 1 on the open first string of a standard guitar. Bar 2 of
/// the piano holds C4 and E4 above C3. The bass has no notes. A 48 kHz take
/// of 10 s starts at 8 s, exactly where bar 5 does.
fn passage(order: Option<&[u128]>) -> Project {
    let four = OrdinaryLength::new(rational(4, 1)).unwrap();
    let mark = |per_minute| TempoMark::quarter(rational(per_minute, 1)).unwrap();
    let tempo = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, mark(120)),
        TempoChange::new(quarters(16), mark(96)),
    ])
    .unwrap();
    let mut timeline = Timeline::new((1..=8).map(|number| Measure::new(bar(number), four)))
        .unwrap()
        .with_tempo(tempo);
    if let Some(order) = order {
        timeline = timeline
            .with_form(order.iter().map(|&number| bar(number)))
            .unwrap();
    }

    let staff = |id: u128, events: Vec<Event>| {
        Staff::new(
            StaffId::new(id).unwrap(),
            [Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
        )
        .unwrap()
    };
    let g1 = Event::new(
        event(G1_EVENT),
        at(1, 0, 1),
        quarter(),
        Note::fretted(note(G1), natural(Step::E, 4), fingering(1, 0)),
    )
    .unwrap();
    let chord = Event::chord(
        event(CHORD_EVENT),
        at(2, 0, 1),
        half(),
        [
            Note::pitched(note(PIANO_C4), natural(Step::C, 4)),
            Note::pitched(note(PIANO_E4), natural(Step::E, 4)),
        ],
    )
    .unwrap();
    let low = Event::new(
        event(LOW_EVENT),
        at(2, 0, 1),
        whole(),
        Note::pitched(note(PIANO_C3), natural(Step::C, 3)),
    )
    .unwrap();
    let score = Score::new([
        Part::new(
            part(GUITAR),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [staff(GUITAR_STAFF, vec![g1])],
        )
        .unwrap(),
        Part::new(
            part(PIANO),
            InstrumentAssignment::piano(),
            [
                staff(PIANO_UPPER, vec![chord]),
                staff(PIANO_LOWER, vec![low]),
            ],
        )
        .unwrap(),
        Part::new(
            part(BASS),
            InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
            [staff(BASS_STAFF, vec![])],
        )
        .unwrap(),
    ])
    .unwrap();

    let source = SourceId::new(TAKE).unwrap();
    let rate = SampleRate::new(48_000).unwrap();
    let take = Clip::new(
        ClipId::new(CLIP).unwrap(),
        source,
        SourceRange::new(SourceFrame::new(0), SourceFrame::new(480_000)).unwrap(),
        Anchor::Elapsed(ElapsedTime::from_seconds(rational(8, 1))),
    );
    let media = Media::new(
        [Source::new(source, rate, 480_000).unwrap()],
        [Track::new(TrackId::new(TRACK).unwrap(), [take]).unwrap()],
    )
    .unwrap();
    Project::with_media(
        ProjectId::new(PROJECT).unwrap(),
        timeline,
        Some(score),
        media,
    )
    .unwrap()
}

/// Everything alternatives A and B may change.
fn melody_and_bass() -> Vec<Target> {
    vec![
        Target::Measures {
            part: part(GUITAR),
            measures: vec![bar(1)],
        },
        Target::Measures {
            part: part(BASS),
            measures: vec![bar(3)],
        },
    ]
}

/// A grant over every bar of every part and everything else.
fn everything() -> Vec<Target> {
    let bars: Vec<MeasureId> = (1..=8).map(bar).collect();
    let mut targets: Vec<Target> = [GUITAR, PIANO, BASS]
        .into_iter()
        .flat_map(|id| {
            [
                Target::Measures {
                    part: part(id),
                    measures: bars.clone(),
                },
                Target::Instrument(part(id)),
            ]
        })
        .collect();
    targets.extend([
        Target::Tempo,
        Target::Form,
        Target::Grid,
        Target::ScoreStructure,
        Target::Track(TrackId::new(TRACK).unwrap()),
    ]);
    targets.extend(
        [GUITAR_STAFF, PIANO_UPPER, PIANO_LOWER, BASS_STAFF]
            .map(|staff| Target::StaffMarkings(StaffId::new(staff).unwrap())),
    );
    targets
}

/// A part of the passage that has no staff yet, and so no voice.
const EMPTY: u128 = 0x2A0A;

/// The passage with a fourth part, a piano without a staff.
fn passage_with_an_empty_part() -> Project {
    let project = passage(None);
    let mut parts = project.score().unwrap().parts().to_vec();
    parts.push(Part::new(part(EMPTY), InstrumentAssignment::piano(), []).unwrap());
    Project::with_media(
        project.id(),
        project.timeline().clone(),
        Some(Score::new(parts).unwrap()),
        project.media().clone(),
    )
    .unwrap()
}

/// A second bass, as an edit by hand adds it.
fn second_bass() -> Command {
    Command::AddPart {
        instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
        staves: 1,
        voices_per_staff: 1,
    }
}

/// The part and the first voice of the first staff that an edit added.
fn added(receipt: &Receipt) -> (PartId, VoiceSlot) {
    let Outcome::Edited { results, .. } = &receipt.outcome else {
        panic!("expected an edit");
    };
    let (part, staff) = match results[0] {
        CommandResult::PartAdded { part, ref staves } => (part, staves[0]),
        CommandResult::StaffAdded { part, staff } => (part, staff),
        ref other => panic!("expected a part or a staff, got {other:?}"),
    };
    (part, VoiceSlot::new(staff, VoiceNumber::new(1).unwrap()))
}

/// Everything, and every bar of one more part.
fn everything_and(part: PartId) -> Vec<Target> {
    let mut targets = everything();
    targets.push(Target::Instrument(part));
    targets.push(Target::Measures {
        part,
        measures: (1..=8).map(bar).collect(),
    });
    targets
}

/// A quarter note on beat 1 of bar 2, as a bass frets it.
fn note_in_bar_two(voice: VoiceSlot) -> Command {
    Command::InsertNote {
        voice,
        position: at(2, 0, 1),
        value: quarter(),
        input: NoteInput::Fret {
            fingering: fingering(3, 3),
            key: g_major(),
        },
    }
}

/// The trusted caller of one session.
struct Desk {
    service: CommandService,
    next: u128,
}

impl Desk {
    fn start(project: Project) -> Self {
        Self {
            service: CommandService::open(project, SessionId::new(SESSION).unwrap()),
            next: 1,
        }
    }

    fn passage() -> Self {
        Self::start(passage(None))
    }

    fn request(&mut self, action: Action) -> Request {
        self.next += 1;
        Request {
            project: ProjectId::new(PROJECT).unwrap(),
            session: SessionId::new(SESSION).unwrap(),
            expected: self.service.revision(),
            operation: OperationId::new(self.next).unwrap(),
            action,
        }
    }

    fn submit(&mut self, action: Action) -> Result<Receipt, CommandError> {
        let request = self.request(action);
        self.service.submit(request)
    }

    /// A manual edit, which must be accepted.
    fn edit(&mut self, commands: impl IntoIterator<Item = Command>) -> Receipt {
        self.submit(Action::Edit {
            commands: commands.into_iter().collect(),
            playability: Playability::Report,
        })
        .unwrap()
    }

    fn undo(&mut self) -> Receipt {
        self.submit(Action::Undo).unwrap()
    }

    fn redo(&mut self) -> Receipt {
        self.submit(Action::Redo).unwrap()
    }

    /// Issues a grant that shows the targets and allows changes to them.
    fn grant(&mut self, targets: Vec<Target>) -> GrantId {
        let scope = WorkScope {
            read: targets.clone(),
            edit: targets,
        };
        self.service.grant_work(&scope).unwrap()
    }

    /// Opens a version under a new grant over the targets.
    fn work(&mut self, targets: Vec<Target>) -> WorkVersionId {
        let grant = self.grant(targets);
        self.open(grant, Playability::Report)
    }

    fn open(&mut self, grant: GrantId, playability: Playability) -> WorkVersionId {
        self.service.work_delegate(grant).open(playability).unwrap()
    }

    /// The delegate of the grant that a version was opened under.
    fn delegate(&mut self, work: WorkVersionId) -> WorkDelegate<'_> {
        let grant = self.service.work(work).unwrap().grant();
        self.service.work_delegate(grant)
    }

    /// Stages on the current work revision.
    fn try_stage(
        &mut self,
        work: WorkVersionId,
        commands: impl IntoIterator<Item = Command>,
    ) -> Result<WorkRevision, WorkError> {
        let expected = self.service.work(work).unwrap().revision();
        let commands: Vec<Command> = commands.into_iter().collect();
        self.delegate(work).stage(work, expected, &commands)
    }

    /// Stages and returns the changes the stage added.
    fn stage(
        &mut self,
        work: WorkVersionId,
        commands: impl IntoIterator<Item = Command>,
    ) -> Vec<ChangeId> {
        let before = self.changes(work).len();
        self.try_stage(work, commands).unwrap();
        self.changes(work)[before..].to_vec()
    }

    fn changes(&self, work: WorkVersionId) -> Vec<ChangeId> {
        let version = self.service.work(work).unwrap();
        version.changes().iter().map(Change::id).collect()
    }

    fn change(&self, work: WorkVersionId, id: ChangeId) -> &Change {
        self.service.work(work).unwrap().change(id).unwrap()
    }

    fn select(
        &mut self,
        work: WorkVersionId,
        changes: &[ChangeId],
    ) -> Result<ProposalId, WorkError> {
        let expected = self.service.work(work).unwrap().revision();
        self.service.select(work, expected, changes)
    }

    fn review(&mut self, proposal: ProposalId) -> ReviewId {
        self.service.review(proposal, Evidence::ScoreOnly).unwrap()
    }

    /// Reviews the score of a proposal and approves it.
    fn publish(&mut self, proposal: ProposalId) -> Result<Receipt, CommandError> {
        let review = self.review(proposal);
        self.submit(Action::Approve { proposal, review })
    }

    fn undo_stack(&self) -> Vec<TransactionId> {
        self.service.undo_stack().collect()
    }

    fn redo_stack(&self) -> Vec<TransactionId> {
        self.service.redo_stack().collect()
    }

    /// The music, revision and both history stacks.
    fn state(&self) -> (Project, Vec<TransactionId>, Vec<TransactionId>) {
        (
            self.service.snapshot().clone(),
            self.undo_stack(),
            self.redo_stack(),
        )
    }
}

/// Written pitch, MIDI note and stop of a note.
fn shown(project: &Project, id: NoteId) -> (SpelledPitch, u8, Option<Fingering>) {
    let note = project.describe_note(id).unwrap();
    (
        note.written().unwrap(),
        note.midi().unwrap(),
        note.fingering(),
    )
}

fn events(project: &Project, staff: u128) -> &[Event] {
    let score = project.score().unwrap();
    score.voice(slot(staff)).unwrap().events()
}

fn transaction(receipt: &Receipt) -> TransactionId {
    receipt.transaction().unwrap()
}

fn inserted(result: &CommandResult) -> (EventId, NoteId) {
    match *result {
        CommandResult::NoteInserted { event, note } => (event, note),
        ref other => panic!("expected an inserted note, got {other:?}"),
    }
}

/// Two bass notes tied over the bar line from bar 3 into bar 4.
fn tie_the_bass(desk: &mut Desk) -> (EventId, NoteId, NoteId) {
    let receipt = desk.edit([
        fretted(BASS_STAFF, at(3, 3, 1), 3, 3),
        fretted(BASS_STAFF, at(4, 0, 1), 3, 3),
        Command::AddTie {
            from: NoteRef::Inserted(0),
            to: NoteRef::Inserted(1),
        },
    ]);
    let Outcome::Edited { results, .. } = &receipt.outcome else {
        panic!("expected an edit");
    };
    let (event, from) = inserted(&results[0]);
    (event, from, inserted(&results[1]).1)
}

mod walkthrough {
    use super::*;

    /// Start frames of the attacks, and start and end of the take, at 48 kHz.
    fn frames(project: &Project) -> (Vec<i64>, (i64, i64)) {
        let list = project.playback(SampleRate::new(48_000).unwrap()).unwrap();
        assert!(list.unplaced().is_empty());
        let mut attacks = Vec::new();
        let mut take = None;
        for entry in list.events() {
            match entry {
                PlaybackEvent::Attack { frame, .. } => attacks.push(frame.get()),
                PlaybackEvent::Clip { start, end, .. } => take = Some((start.get(), end.get())),
            }
        }
        (attacks, take.unwrap())
    }

    /// Frames of the downbeats of bars 5 and 6 and of the end, at 48 kHz.
    fn downbeats(project: &Project) -> [i64; 3] {
        let tempo = project.timeline().tempo();
        let rate = SampleRate::new(48_000).unwrap();
        [16, 20, 32].map(|quarter| tempo.frame(quarters(quarter), rate).unwrap().get())
    }

    /// The musician walkthrough of the AI1 acceptance cases, on the core alone.
    #[test]
    fn one_change_of_two_alternatives_becomes_one_undo_step() {
        let mut desk = Desk::passage();
        let open = desk.service.snapshot().clone();
        assert_eq!(open.revision(), Revision::new(0));
        assert_eq!(
            shown(&open, note(G1)),
            (natural(Step::E, 5), 64, Some(fingering(1, 0)))
        );
        assert_eq!(downbeats(&open), [384_000, 504_000, 864_000]);
        assert_eq!(
            frames(&open),
            (vec![0, 96_000, 96_000, 96_000], (384_000, 864_000))
        );

        // Two alternatives on one granted base.
        let grant = desk.grant(melody_and_bass());
        let a = desk.open(grant, Playability::Require);
        let b = desk.open(grant, Playability::Require);
        let from_a = desk.stage(a, [to_fret(note(G1), 1, 2), bass_c2()]);
        let from_b = desk.stage(b, [to_fret(note(G1), 1, 3)]);
        assert_eq!((from_a.len(), from_b.len()), (2, 1));
        let candidate_a = desk.service.work(a).unwrap().candidate().clone();
        let candidate_b = desk.service.work(b).unwrap().candidate().clone();
        assert_eq!(
            shown(&candidate_a, note(G1)),
            (
                pitch(Step::F, Alteration::Sharp, 5),
                66,
                Some(fingering(1, 2))
            )
        );
        let (_, c2) = inserted(&desk.change(a, from_a[1]).results()[0]);
        assert_eq!(
            shown(&candidate_a, c2),
            (natural(Step::C, 3), 36, Some(fingering(3, 3)))
        );
        assert_eq!(
            shown(&candidate_b, note(G1)),
            (natural(Step::G, 5), 67, Some(fingering(1, 3)))
        );
        assert!(events(&candidate_b, BASS_STAFF).is_empty());
        assert_eq!(desk.service.snapshot(), &open);
        assert_eq!(desk.service.revision(), Revision::new(0));
        assert!(desk.undo_stack().is_empty());

        // The musician changes the piano by hand.
        let manual = desk.edit([to_pitch(note(PIANO_C4), natural(Step::D, 4))]);
        assert_eq!(manual.revision, Revision::new(1));
        assert_eq!(desk.undo_stack(), [transaction(&manual)]);
        for work in [a, b] {
            let base = desk.service.work(work).unwrap().base();
            assert_eq!(base, &open);
            assert_eq!(base.revision(), Revision::new(0));
        }

        // Only the guitar edit of A, on the project with the manual D4.
        let chosen = desk.select(a, &from_a[..1]).unwrap();
        let proposal = desk.service.proposal(chosen).unwrap();
        assert_eq!(proposal.base(), Revision::new(1));
        assert_eq!(proposal.grant(), Some(grant));
        let selection = proposal.selection().unwrap();
        assert_eq!(
            (selection.work, selection.revision),
            (a, WorkRevision::new(1))
        );
        assert_eq!(selection.changes, from_a[..1]);
        assert_eq!(proposal.commands(), [to_fret(note(G1), 1, 2)]);
        let [change] = proposal.notes() else {
            panic!("one note changes, got {:?}", proposal.notes());
        };
        let before = change.before.as_ref().unwrap();
        let after = change.after.as_ref().unwrap();
        assert_eq!((before.note, before.midi()), (note(G1), Some(64)));
        assert_eq!((after.note, after.midi()), (note(G1), Some(66)));
        let result = proposal.candidate().unwrap().clone();
        assert_eq!(shown(&result, note(PIANO_C4)).1, 62);
        assert!(events(&result, BASS_STAFF).is_empty());
        assert_eq!(desk.service.revision(), Revision::new(1));
        assert_eq!(desk.undo_stack().len(), 1);

        // Approve, lose the reply, and send the identical request again.
        let review = desk.review(chosen);
        let approve = desk.request(Action::Approve {
            proposal: chosen,
            review,
        });
        let approved = desk.service.submit(approve.clone()).unwrap();
        assert_eq!(approved.revision, Revision::new(2));
        assert_eq!(desk.service.submit(approve.clone()), Ok(approved.clone()));
        assert_eq!(
            desk.undo_stack(),
            [transaction(&manual), transaction(&approved)]
        );
        let published = desk.service.snapshot().clone();
        assert_eq!(published.score(), result.score());
        assert_eq!(shown(&published, note(G1)).1, 66);
        assert_eq!(events(&published, GUITAR_STAFF)[0].position(), at(1, 0, 1));
        assert_eq!(shown(&published, note(PIANO_C4)).1, 62);
        assert_eq!(shown(&published, note(PIANO_E4)).1, 64);
        assert_eq!(shown(&published, note(PIANO_C3)).1, 48);
        assert!(events(&published, BASS_STAFF).is_empty());
        assert_eq!(published.media(), open.media());
        assert_eq!(downbeats(&published), [384_000, 504_000, 864_000]);
        assert_eq!(
            frames(&published),
            (vec![0, 96_000, 96_000, 96_000], (384_000, 864_000))
        );

        // The selection is spent, B is stale, and the operation is taken.
        let again = desk.submit(Action::Approve {
            proposal: chosen,
            review,
        });
        assert_eq!(
            again,
            Err(CommandError::ProposalConsumed {
                proposal: chosen,
                transaction: Some(transaction(&approved)),
            })
        );
        assert_eq!(
            desk.select(b, &from_b),
            Err(WorkError::BaseChanged {
                work: b,
                changed: vec![cell(GUITAR_STAFF, 1)],
            })
        );
        let mut altered = approve.clone();
        altered.action = Action::Undo;
        assert_eq!(
            desk.service.submit(altered),
            Err(CommandError::OperationConflict(approve.operation))
        );
        assert_eq!(desk.service.snapshot(), &published);

        // One targeted Undo takes back exactly this change, and Redo restores
        // it with the same identities.
        let undone = desk
            .submit(Action::UndoTransaction(transaction(&approved)))
            .unwrap();
        assert_eq!(undone.revision, Revision::new(3));
        assert_eq!(
            shown(desk.service.snapshot(), note(G1)),
            (natural(Step::E, 5), 64, Some(fingering(1, 0)))
        );
        assert_eq!(shown(desk.service.snapshot(), note(PIANO_C4)).1, 62);
        assert!(matches!(
            desk.select(b, &from_b),
            Err(WorkError::BaseChanged { .. })
        ));
        assert_eq!(desk.service.submit(approve), Ok(approved));
        assert_eq!(desk.service.revision(), Revision::new(3));
        let redone = desk.submit(Action::Redo).unwrap();
        assert_eq!(redone.revision, Revision::new(4));
        assert_eq!(desk.service.snapshot().score(), published.score());
    }

    #[test]
    fn a_selection_made_before_the_manual_edit_keeps_that_edit() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        let both = desk.select(work, &staged).unwrap();
        desk.edit([to_pitch(note(PIANO_C4), natural(Step::D, 4))]);
        let approved = desk.publish(both).unwrap();
        assert_eq!(approved.revision, Revision::new(2));
        let published = desk.service.snapshot();
        assert_eq!(shown(published, note(PIANO_C4)).1, 62);
        assert_eq!(shown(published, note(G1)).1, 66);
        assert_eq!(events(published, BASS_STAFF).len(), 1);
    }
}

mod stages {
    use super::*;

    #[test]
    fn a_later_stage_works_on_what_an_earlier_one_made() {
        let mut desk = Desk::passage();
        let open = desk.state();
        let work = desk.work(melody_and_bass());
        let first = desk.stage(work, [bass_c2()]);
        assert_eq!(
            desk.service.work(work).unwrap().revision(),
            WorkRevision::new(1)
        );
        let (bass_event, c2) = inserted(&desk.change(work, first[0]).results()[0]);

        let second = desk.stage(work, [to_fret(c2, 3, 5)]);
        let version = desk.service.work(work).unwrap();
        assert_eq!(version.revision(), WorkRevision::new(2));
        // String 3 of the bass is A1, MIDI 33, so fret 5 sounds D2, MIDI 38,
        // and is written an octave higher.
        assert_eq!(
            shown(version.candidate(), c2),
            (natural(Step::D, 3), 38, Some(fingering(3, 5)))
        );
        let [only] = events(version.candidate(), BASS_STAFF) else {
            panic!("the second stage edits the note of the first");
        };
        assert_eq!((only.id(), only.position()), (bass_event, at(3, 0, 1)));
        assert_eq!(version.candidate().revision(), Revision::new(0));
        assert_eq!(desk.change(work, first[0]).stage(), WorkRevision::new(1));
        assert_eq!(desk.change(work, second[0]).stage(), WorkRevision::new(2));
        // The edit of the inserted note needs the insertion.
        assert_eq!(desk.change(work, second[0]).requires(), first);
        // Nothing of this reached the project except the retired identities.
        let now = desk.state();
        assert_eq!(now.0.score(), open.0.score());
        assert_eq!(
            (now.0.revision(), now.1, now.2),
            (Revision::new(0), vec![], vec![])
        );
    }

    #[test]
    fn a_failed_stage_keeps_the_last_candidate_and_work_revision() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        desk.stage(work, [to_fret(note(G1), 1, 2)]);
        let safe = desk.service.work(work).unwrap().candidate().clone();
        let seen = desk.delegate(work).view(Some(work)).unwrap();
        let changes = desk.changes(work);
        let main = desk.state();

        // A valid command followed by one that has no room.
        let failed = desk.try_stage(work, [bass_c2(), bass_c2()]);
        let Err(WorkError::Command(reason)) = &failed else {
            panic!("the bar is taken, got {failed:?}");
        };
        assert!(
            matches!(
                **reason,
                CommandError::Rejected {
                    command: 1,
                    reason: Rejection::Overlap { .. },
                }
            ),
            "{reason:?}"
        );
        let version = desk.service.work(work).unwrap();
        assert_eq!(version.candidate(), &safe);
        assert_eq!(version.candidate().diagnostics(), safe.diagnostics());
        assert_eq!(version.revision(), WorkRevision::new(1));
        assert_eq!(desk.changes(work), changes);
        assert_eq!(desk.delegate(work).view(Some(work)), Ok(seen));
        // Only the identities that the failed batch took are gone.
        let now = desk.state();
        assert_eq!(now.0.revision(), main.0.revision());
        assert_eq!(now.0.score(), main.0.score());
        assert_eq!(now.0.diagnostics(), main.0.diagnostics());
        assert_eq!((now.1, now.2), (main.1, main.2));
        // The version goes on from the last safe candidate.
        assert_eq!(desk.stage(work, [bass_c2()]).len(), 1);
        assert_eq!(
            desk.service.work(work).unwrap().revision(),
            WorkRevision::new(2)
        );
    }

    #[test]
    fn a_stage_that_changes_nothing_adds_no_change() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        assert_eq!(
            desk.try_stage(work, [to_fret(note(G1), 1, 0)]),
            Ok(WorkRevision::INITIAL)
        );
        assert_eq!(desk.try_stage(work, []), Ok(WorkRevision::INITIAL));
        // Two commands that cancel out leave the music as it was.
        assert_eq!(
            desk.try_stage(work, [to_fret(note(G1), 1, 2), to_fret(note(G1), 1, 0)]),
            Ok(WorkRevision::INITIAL)
        );
        assert_eq!(desk.changes(work), []);
    }

    #[test]
    fn a_version_holds_a_bounded_number_of_changes() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        // Frets 1 and 2 in turn, so that every command changes the music.
        let turns = |count: usize| {
            let fret = |index| if index % 2 == 0 { 1 } else { 2 };
            (0..count).map(move |index| to_fret(note(G1), 1, fret(index)))
        };
        assert_eq!(WorkVersion::MAX_CHANGES, 1_024);
        let full = Err(WorkError::TooManyChanges(work));
        assert_eq!(desk.try_stage(work, turns(1_025)), full);
        assert!(desk.changes(work).is_empty());

        assert_eq!(desk.stage(work, turns(1_023)).len(), 1_023);
        assert_eq!(desk.try_stage(work, turns(2)), full);
        let last = desk.stage(work, [bass_c2()]);
        assert_eq!(desk.try_stage(work, turns(1)), full);
        let version = desk.service.work(work).unwrap();
        assert_eq!(version.changes().len(), 1_024);
        assert_eq!(version.revision(), WorkRevision::new(2));
        // What the version holds can still be selected.
        assert!(desk.select(work, &last).is_ok());
    }

    #[test]
    fn a_batch_names_what_it_inserts_only_by_the_index_of_the_command() {
        // The first stage issues 0x8A04 and 0x8A05, after the largest identity
        // of the passage. The second one issues 0x8A06 and 0x8A07. Naming
        // them does not make them valid inside the batch that creates them.
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        desk.stage(work, [bass_c2()]);
        let guessed = note(0x8A07);
        let refused = desk.try_stage(
            work,
            [
                fretted(BASS_STAFF, at(3, 1, 1), 3, 5),
                to_fret(guessed, 3, 7),
            ],
        );
        assert_eq!(refused, Err(WorkError::OutOfScope { command: 1 }));
    }

    #[test]
    fn every_command_stays_within_the_grant() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let work = desk.open(grant, Playability::Report);
        let outside = to_pitch(note(PIANO_C4), natural(Step::D, 4));
        let back = to_pitch(note(PIANO_C4), natural(Step::C, 4));
        let refused = |command| Err(WorkError::OutOfScope { command });
        assert_eq!(desk.try_stage(work, [outside.clone()]), refused(0));
        assert_eq!(
            desk.try_stage(work, [to_fret(note(G1), 1, 2), outside.clone()]),
            refused(1)
        );
        // A step outside is refused even when a later command takes it back.
        assert_eq!(
            desk.try_stage(work, [outside, back, to_fret(note(G1), 1, 2)]),
            refused(0)
        );
        let version = desk.service.work(work).unwrap();
        assert_eq!(version.revision(), WorkRevision::INITIAL);
        assert_eq!(version.candidate().score(), version.base().score());
        assert!(version.changes().is_empty());
    }

    #[test]
    fn stages_and_selections_keep_the_promise_about_playable_notes() {
        let mut desk = Desk::passage();
        let two = VoiceNumber::new(2).unwrap();
        desk.edit([Command::AddVoice {
            staff: StaffId::new(GUITAR_STAFF).unwrap(),
            voice: two,
        }]);
        let grant = desk.grant(melody_and_bass());
        let work = desk.open(grant, Playability::Require);
        // A4 on string 1 against the open E4 that `g1` holds on it.
        let above = Command::InsertNote {
            voice: VoiceSlot::new(StaffId::new(GUITAR_STAFF).unwrap(), two),
            position: at(1, 0, 1),
            value: quarter(),
            input: NoteInput::Fret {
                fingering: fingering(1, 5),
                key: g_major(),
            },
        };
        let conflict = |refused: WorkError| {
            let WorkError::Command(reason) = &refused else {
                panic!("expected an unplayable result, got {refused:?}");
            };
            let CommandError::Unplayable { diagnostics, .. } = &**reason else {
                panic!("expected an unplayable result, got {reason:?}");
            };
            let [Diagnostic::StringConflict { note, other }] = diagnostics[..] else {
                panic!("one string is taken twice, got {diagnostics:?}");
            };
            [note, other]
        };
        let refused = conflict(desk.try_stage(work, [above.clone()]).unwrap_err());
        assert!(refused.contains(&note(G1)), "{refused:?}");
        assert_eq!(
            desk.service.work(work).unwrap().revision(),
            WorkRevision::INITIAL
        );

        // With `g1` on string 2, fret 5, still E4, both can sound.
        let staged = desk.stage(work, [to_fret(note(G1), 2, 5), above]);
        let candidate = desk.service.work(work).unwrap().candidate();
        assert_eq!(shown(candidate, note(G1)).1, 64);
        assert!(candidate.diagnostics().is_empty());
        // The new note alone would meet `g1` on string 1 again. Neither change
        // is a prerequisite of the other: the result is what is refused.
        assert!(desk.change(work, staged[1]).requires().is_empty());
        let error = desk.select(work, &staged[1..]).unwrap_err();
        if let WorkError::Command(reason) = &error
            && let CommandError::Unplayable { notes, .. } = &**reason
        {
            // The report names the note that only the selection holds, with
            // the command that made it.
            let (_, new) = inserted(&desk.change(work, staged[1]).results()[0]);
            let mut report: Vec<_> = notes
                .iter()
                .map(|entry| (entry.source.note, entry.created, &entry.commands[..]))
                .collect();
            report.sort_by_key(|&(_, created, _)| created);
            assert_eq!(report, [(note(G1), false, &[][..]), (new, true, &[0][..])]);
        }
        let refused = conflict(error);
        assert!(refused.contains(&note(G1)), "{refused:?}");
        assert!(desk.select(work, &staged[..1]).is_ok());
        assert!(desk.select(work, &staged).is_ok());
    }

    #[test]
    fn work_needs_a_live_grant_a_live_version_and_its_work_revision() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let work = desk.open(grant, Playability::Report);
        let commands = [to_fret(note(G1), 1, 2)];
        let ahead = WorkRevision::new(1);
        let stale = |expected, current| WorkError::StaleWork { expected, current };
        let mut delegate = desk.service.work_delegate(grant);
        assert_eq!(
            delegate.stage(work, ahead, &commands),
            Err(stale(ahead, WorkRevision::INITIAL))
        );
        assert_eq!(
            delegate.stage(work, WorkRevision::INITIAL, &commands),
            Ok(ahead)
        );
        assert_eq!(
            delegate.stage(work, WorkRevision::INITIAL, &commands),
            Err(stale(WorkRevision::INITIAL, ahead))
        );
        let staged = desk.changes(work);
        assert_eq!(
            desk.service.select(work, WorkRevision::INITIAL, &staged),
            Err(stale(WorkRevision::INITIAL, ahead))
        );

        let other = desk.open(grant, Playability::Report);
        desk.service.discard_work(other).unwrap();
        assert!(desk.service.work(other).is_none());
        let unknown = WorkVersionId::new(0x9999).unwrap();
        for (work, error) in [
            (other, WorkError::WorkDiscarded(other)),
            (unknown, WorkError::UnknownWork(unknown)),
        ] {
            let initial = WorkRevision::INITIAL;
            assert_eq!(
                desk.service.select(work, initial, &staged),
                Err(error.clone())
            );
            assert_eq!(desk.service.discard_work(work), Err(error.clone()));
            let mut delegate = desk.service.work_delegate(grant);
            assert_eq!(delegate.stage(work, initial, &commands), Err(error.clone()));
            assert_eq!(delegate.view(Some(work)), Err(error.clone()));
            assert_eq!(delegate.discard(work), Err(error));
        }

        desk.service.revoke_grant(grant).unwrap();
        let revoked = WorkError::from(CommandError::GrantRevoked(grant));
        assert_eq!(desk.select(work, &staged), Err(revoked.clone()));
        let mut delegate = desk.service.work_delegate(grant);
        assert_eq!(delegate.stage(work, ahead, &commands), Err(revoked.clone()));
        assert_eq!(delegate.select(work, ahead, &staged), Err(revoked.clone()));
        assert_eq!(delegate.open(Playability::Report), Err(revoked.clone()));
        assert_eq!(delegate.view(None), Err(revoked.clone()));
        assert_eq!(delegate.discard(work), Err(revoked));
        // The trusted caller can still look at the last candidate.
        let last = desk.service.work(work).unwrap().candidate();
        assert_eq!(shown(last, note(G1)).1, 66);
    }
}

mod identities {
    use super::*;

    #[test]
    fn alternatives_and_manual_edits_never_share_an_identity() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let a = desk.open(grant, Playability::Report);
        let b = desk.open(grant, Playability::Report);
        // The largest identity of the passage is the clip, 0x8A03.
        let in_a = desk.stage(a, [bass_c2()]);
        assert_eq!(
            inserted(&desk.change(a, in_a[0]).results()[0]),
            (event(0x8A04), note(0x8A05))
        );
        // A failed stage retires what it issued.
        desk.try_stage(a, [fretted(BASS_STAFF, at(3, 1, 1), 3, 5), bass_c2()])
            .unwrap_err();
        let in_b = desk.stage(b, [bass_c2()]);
        assert_eq!(
            inserted(&desk.change(b, in_b[0]).results()[0]),
            (event(0x8A08), note(0x8A09))
        );
        let manual = desk.edit([fretted(BASS_STAFF, at(4, 0, 1), 3, 3)]);
        let Outcome::Edited { results, .. } = &manual.outcome else {
            panic!("expected an edit");
        };
        assert_eq!(inserted(&results[0]), (event(0x8A0A), note(0x8A0B)));
        // Neither Undo nor a discarded version gives one back.
        desk.undo();
        desk.service.discard_work(b).unwrap();
        let more = desk.stage(a, [fretted(BASS_STAFF, at(3, 1, 1), 3, 5)]);
        assert_eq!(
            inserted(&desk.change(a, more[0]).results()[0]),
            (event(0x8A0C), note(0x8A0D))
        );
    }

    #[test]
    fn the_published_identities_are_the_ones_the_version_showed() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(
            work,
            [
                fretted(BASS_STAFF, at(3, 0, 1), 3, 3),
                fretted(BASS_STAFF, at(3, 1, 1), 3, 5),
                fretted(BASS_STAFF, at(3, 2, 1), 3, 7),
            ],
        );
        let shown: Vec<_> = staged
            .iter()
            .map(|&id| inserted(&desk.change(work, id).results()[0]))
            .collect();
        // Without the first insertion the others keep their own identities.
        let proposal = desk.select(work, &staged[1..]).unwrap();
        let reviewed = desk.service.proposal(proposal).unwrap().results().to_vec();
        let receipt = desk.publish(proposal).unwrap();
        let Outcome::Edited { results, .. } = &receipt.outcome else {
            panic!("expected a commit");
        };
        assert_eq!(results, &reviewed);
        let published: Vec<_> = events(desk.service.snapshot(), BASS_STAFF)
            .iter()
            .map(|event| (event.id(), event.notes()[0].id()))
            .collect();
        assert_eq!(published, shown[1..]);
    }

    #[test]
    fn a_note_that_comes_and_goes_within_one_change_keeps_its_identity() {
        let mut desk = Desk::passage();
        let neck = StaffId::new(GUITAR_STAFF).unwrap();
        let two = VoiceNumber::new(2).unwrap();
        // 91 bass notes on one string make 4,095 conflicts and a second note
        // on the string of `g1` one more, which is the most a project holds.
        let crowd = (1..91).map(|_| tone(EventRef::Inserted(0), 1, 0));
        desk.edit(
            [fretted(BASS_STAFF, at(5, 0, 1), 1, 0)]
                .into_iter()
                .chain(crowd),
        );
        desk.edit([
            tone(EventRef::Existing(event(G1_EVENT)), 1, 1),
            Command::AddVoice {
                staff: neck,
                voice: two,
            },
        ]);
        let work = desk.work(melody_and_bass());
        // The first note takes the string once more, so the music is valid
        // again only when the note is gone.
        let staged = desk.stage(
            work,
            [
                Command::InsertNote {
                    voice: VoiceSlot::new(neck, two),
                    position: at(1, 0, 1),
                    value: quarter(),
                    input: NoteInput::Fret {
                        fingering: fingering(1, 5),
                        key: g_major(),
                    },
                },
                Command::DeleteEvent {
                    event: EventRef::Inserted(0),
                },
                bass_c2(),
            ],
        );
        let [gone, kept] = staged[..] else {
            panic!("expected two changes, got {staged:?}");
        };
        let (gone, kept) = (desk.change(work, gone), desk.change(work, kept));
        assert_eq!((gone.commands().len(), gone.effect().events.len()), (2, 0));
        let (gone, kept) = (inserted(&gone.results()[0]), inserted(&kept.results()[0]));
        assert!(
            gone.0 != kept.0 && gone.1 != kept.1,
            "{gone:?} and {kept:?}"
        );
    }
}

mod prerequisites {
    use librecompose_project_core::{Clef, CopyScope, Dynamic, GraceKind};

    use super::*;

    /// Stages the commands as one batch and returns, for every change, the
    /// indices of the changes it names as prerequisites.
    fn requirements(project: Project, commands: Vec<Command>) -> Vec<Vec<usize>> {
        let mut desk = Desk::start(project);
        let work = desk.work(everything());
        let staged = desk.stage(work, commands);
        staged
            .iter()
            .map(|&id| {
                let requires = desk.change(work, id).requires();
                requires
                    .iter()
                    .map(|required| staged.iter().position(|id| id == required).unwrap())
                    .collect()
            })
            .collect()
    }

    fn insert(staff: u128, position: MeasurePosition, value: WrittenValue) -> Command {
        Command::InsertNote {
            voice: slot(staff),
            position,
            value,
            input: NoteInput::Fret {
                fingering: fingering(1, 5),
                key: g_major(),
            },
        }
    }

    #[test]
    fn a_chord_tone_needs_the_event_it_joins() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(
            work,
            [
                fretted(BASS_STAFF, at(3, 0, 1), 3, 3),
                fretted(BASS_STAFF, at(3, 1, 1), 3, 5),
                tone(EventRef::Inserted(1), 2, 5),
            ],
        );
        assert_eq!(desk.change(work, staged[2]).requires(), [staged[1]]);
        assert_eq!(
            desk.select(work, &staged[2..]),
            Err(WorkError::MissingPrerequisites {
                change: staged[2],
                missing: vec![staged[1]],
            })
        );
        // Leaving out the first command does not move the chord tone to
        // another event.
        let (second, _) = inserted(&desk.change(work, staged[1]).results()[0]);
        let proposal = desk.select(work, &staged[1..]).unwrap();
        let candidate = desk.service.proposal(proposal).unwrap().candidate();
        let [only] = events(candidate.unwrap(), BASS_STAFF) else {
            panic!("only the second event is selected");
        };
        assert_eq!((only.id(), only.position()), (second, at(3, 1, 1)));
        // D2 on string 3, fret 5 and G2 on string 2, fret 5.
        let midi: Vec<u8> = only
            .notes()
            .iter()
            .map(|note| shown(candidate.unwrap(), note.id()).1)
            .collect();
        assert_eq!(midi, [38, 43]);
    }

    #[test]
    fn a_tie_needs_both_of_its_notes() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let staged = desk.stage(
            work,
            [
                fretted(BASS_STAFF, at(3, 3, 1), 3, 3),
                fretted(BASS_STAFF, at(4, 0, 1), 3, 3),
                Command::AddTie {
                    from: NoteRef::Inserted(0),
                    to: NoteRef::Inserted(1),
                },
            ],
        );
        assert_eq!(desk.change(work, staged[2]).requires(), &staged[..2]);
        for missing in [0, 1] {
            assert_eq!(
                desk.select(work, &[staged[1 - missing], staged[2]]),
                Err(WorkError::MissingPrerequisites {
                    change: staged[2],
                    missing: vec![staged[missing]],
                })
            );
        }
        let proposal = desk.select(work, &staged).unwrap();
        let candidate = desk.service.proposal(proposal).unwrap().candidate();
        assert_eq!(candidate.unwrap().score().unwrap().ties().len(), 1);
    }

    #[test]
    fn both_ends_of_a_tie_move_in_one_change() {
        let mut desk = Desk::passage();
        let (_, from, to) = tie_the_bass(&mut desk);
        let work = desk.work(everything());
        // Either edit alone would tie two different pitches.
        let staged = desk.stage(
            work,
            [
                to_fret(note(G1), 1, 2),
                to_fret(from, 3, 5),
                to_fret(to, 3, 5),
                to_fret(note(G1), 1, 3),
            ],
        );
        let commands: Vec<usize> = staged
            .iter()
            .map(|&id| desk.change(work, id).commands().len())
            .collect();
        assert_eq!(commands, [1, 2, 1]);
        let requires: Vec<_> = staged
            .iter()
            .map(|&id| desk.change(work, id).requires().to_vec())
            .collect();
        assert_eq!(requires, [vec![], vec![], vec![staged[0]]]);
        let proposal = desk.select(work, &staged[1..2]).unwrap();
        let candidate = desk.service.proposal(proposal).unwrap().candidate();
        let candidate = candidate.unwrap().clone();
        assert_eq!(shown(&candidate, from).1, 38);
        assert_eq!(shown(&candidate, to).1, 38);
        assert_eq!(shown(&candidate, note(G1)).1, 64);
    }

    #[test]
    fn a_note_needs_the_change_that_untied_it() {
        let mut desk = Desk::passage();
        let (_, from, to) = tie_the_bass(&mut desk);
        let work = desk.work(everything());
        // The second note can move only because the tie is gone.
        let staged = desk.stage(work, [Command::RemoveTie { from, to }, to_fret(to, 3, 5)]);
        assert_eq!(desk.change(work, staged[1]).requires(), &staged[..1]);
        assert_eq!(
            desk.select(work, &staged[1..]),
            Err(WorkError::MissingPrerequisites {
                change: staged[1],
                missing: vec![staged[0]],
            })
        );
        assert!(desk.select(work, &staged[..1]).is_ok());
    }

    #[test]
    fn a_grace_note_needs_the_change_that_freed_its_place() {
        let ornament = |measure, sequence, fret| Command::InsertGraceNote {
            voice: slot(GUITAR_STAFF),
            position: at(measure, 0, 1),
            sequence,
            kind: GraceKind::Acciaccatura,
            value: quarter(),
            input: NoteInput::Fret {
                fingering: fingering(2, fret),
                key: g_major(),
            },
        };
        let mut desk = Desk::passage();
        let by_hand = desk.edit([ornament(1, 0, 1)]);
        let Outcome::Edited { results, .. } = &by_hand.outcome else {
            panic!("expected an edit");
        };
        let CommandResult::GraceNoteInserted { grace, .. } = results[0] else {
            panic!("expected a grace note, got {results:?}");
        };
        let requires = requirements(
            desk.service.snapshot().clone(),
            vec![
                Command::DeleteGraceEvent { grace },
                ornament(1, 0, 3),
                // Another place in the same bar, and the same one elsewhere.
                ornament(1, 1, 3),
                ornament(2, 0, 3),
                // It sounds on the beat of the ornaments, not in their place.
                to_fret(note(G1), 1, 2),
            ],
        );
        assert_eq!(requires, [vec![], vec![0], vec![], vec![], vec![]]);
    }

    #[test]
    fn music_in_a_new_part_needs_the_part() {
        let mut desk = Desk::passage();
        let mut targets = everything();
        let work = desk.work(targets.clone());
        let add = Command::AddPart {
            instrument: InstrumentAssignment::piano(),
            staves: 1,
            voices_per_staff: 1,
        };
        let staged = desk.stage(work, [add.clone()]);
        let CommandResult::PartAdded { part, ref staves } =
            desk.change(work, staged[0]).results()[0]
        else {
            panic!("expected a part");
        };
        let voice = VoiceSlot::new(staves[0], VoiceNumber::new(1).unwrap());
        let melody = Command::InsertNote {
            voice,
            position: at(1, 0, 1),
            value: quarter(),
            input: NoteInput::Pitched {
                written: natural(Step::C, 4),
            },
        };
        // Its bars are outside the grant, which only names parts that existed.
        assert_eq!(
            desk.try_stage(work, [melody.clone()]),
            Err(WorkError::OutOfScope { command: 0 })
        );

        // The same steps give the same part in another session, whose grant
        // names it from the start.
        targets.push(Target::Measures {
            part,
            measures: vec![bar(1)],
        });
        let mut desk = Desk::passage();
        let work = desk.work(targets);
        let staged = desk.stage(work, [add]);
        assert!(matches!(
            desk.change(work, staged[0]).results()[0],
            CommandResult::PartAdded { part: again, .. } if again == part
        ));
        let music = desk.stage(work, [to_fret(note(G1), 1, 2), melody]);
        assert!(desk.change(work, music[0]).requires().is_empty());
        assert_eq!(desk.change(work, music[1]).requires(), staged);
        // The part and the music in it are selected and published together.
        let proposal = desk.select(work, &[staged[0], music[1]]).unwrap();
        assert_eq!(desk.publish(proposal).unwrap().revision, Revision::new(1));
        let published = desk.service.snapshot().score().unwrap();
        assert_eq!(published.part(part).unwrap().staves().len(), 1);
        assert_eq!(events(desk.service.snapshot(), GUITAR_STAFF).len(), 1);
    }

    #[test]
    fn events_need_each_other_only_where_they_share_time_in_one_voice() {
        // In one voice: beats 1 to 2, beats 3 to 4, then beat 2 after the
        // first event was shortened. The last insertion takes the time the
        // shortened event gave up. The bar of the other staff is separate.
        let requires = requirements(
            passage(None),
            vec![
                insert(BASS_STAFF, at(3, 0, 1), half()),
                insert(BASS_STAFF, at(3, 2, 1), half()),
                Command::ChangeDuration {
                    event: EventRef::Inserted(0),
                    value: quarter(),
                },
                insert(BASS_STAFF, at(3, 1, 1), quarter()),
                insert(GUITAR_STAFF, at(3, 0, 1), whole()),
                insert(BASS_STAFF, at(4, 0, 1), whole()),
            ],
        );
        // The insertion at beat 2 needs the shortening, which needs the first
        // insertion in turn.
        assert_eq!(requires, [vec![], vec![], vec![0], vec![2], vec![], vec![]]);
    }

    #[test]
    fn a_note_needs_the_change_that_freed_its_beat_and_not_one_that_ends_before_it() {
        // Beat 2 and beats 3 to 4 of an empty guitar bar. The longer note
        // goes, the shorter one grows over beat 3, and beat 4 gets a note.
        let placed = |beat| at(2, beat, 1);
        let requires = requirements(
            passage(None),
            vec![
                insert(GUITAR_STAFF, placed(1), quarter()),
                insert(GUITAR_STAFF, placed(2), half()),
                Command::DeleteEvent {
                    event: EventRef::Inserted(1),
                },
                Command::ChangeDuration {
                    event: EventRef::Inserted(0),
                    value: half(),
                },
                insert(GUITAR_STAFF, placed(3), quarter()),
            ],
        );
        // The last note needs the deletion that freed its beat. The change
        // before it reaches only as far as beat 3 and does not stand in for
        // the deletion.
        assert_eq!(requires, [vec![], vec![], vec![1], vec![0, 2], vec![2]]);
    }

    #[test]
    fn music_needs_the_instrument_grid_and_form_it_was_written_for() {
        let requires = requirements(
            passage(None),
            vec![
                to_fret(note(G1), 1, 2),
                to_pitch(note(PIANO_C4), natural(Step::D, 4)),
                drop_d(),
                fretted(GUITAR_STAFF, at(2, 0, 1), 6, 0),
                fretted(BASS_STAFF, at(3, 0, 1), 3, 3),
                Command::ChangeForm {
                    order: (1..=8).chain([1, 2]).map(bar).collect(),
                },
                fretted(BASS_STAFF, at(4, 0, 1), 3, 3),
                Command::SetWrittenTempo {
                    position: at(1, 0, 1),
                    mark: TempoMark::quarter(rational(120, 1)).unwrap(),
                },
                fretted(BASS_STAFF, at(5, 0, 1), 3, 3),
            ],
        );
        assert_eq!(
            requires,
            [
                vec![],
                vec![],
                // A retuning reads the whole document.
                vec![0, 1],
                vec![2],
                // The bass was not retuned.
                vec![],
                // So does a change of form.
                vec![3, 4],
                vec![5],
                // And a mark on the grid, which the next note then needs.
                vec![6],
                vec![7],
            ]
        );
    }

    #[test]
    fn a_piece_of_a_clip_needs_the_split_that_made_it() {
        let split = |clip, frame| Command::SplitClip {
            clip,
            at: SourceFrame::new(frame),
        };
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        // The take of 480,000 frames is cut in the middle, then its second
        // half once more.
        let first = desk.stage(work, [split(ClipId::new(CLIP).unwrap(), 240_000)]);
        let CommandResult::ClipSplit { piece, .. } = desk.change(work, first[0]).results()[0]
        else {
            panic!("expected a split");
        };
        let second = desk.stage(work, [split(piece, 360_000)]);
        assert_eq!(desk.change(work, second[0]).requires(), first);
        assert_eq!(
            desk.select(work, &second),
            Err(WorkError::MissingPrerequisites {
                change: second[0],
                missing: first,
            })
        );
    }

    #[test]
    fn the_split_of_a_new_clip_needs_the_change_that_added_it() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let addition = desk.stage(
            work,
            [Command::AddClip {
                track: TrackId::new(TRACK).unwrap(),
                source: SourceId::new(TAKE).unwrap(),
                range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(480_000)).unwrap(),
                anchor: Anchor::Elapsed(ElapsedTime::from_seconds(rational(20, 1))),
                link: None,
            }],
        );
        let CommandResult::ClipAdded { clip, .. } = desk.change(work, addition[0]).results()[0]
        else {
            panic!("expected a new clip");
        };
        let split = desk.stage(
            work,
            [Command::SplitClip {
                clip,
                at: SourceFrame::new(240_000),
            }],
        );
        assert_eq!(desk.change(work, split[0]).requires(), addition);
    }

    #[test]
    fn a_command_that_changes_nothing_needs_the_change_that_left_its_note_so() {
        // The second command finds the note where the first has put it. It is
        // a change of its own that does nothing, and it needs the first.
        let requires = requirements(
            passage(None),
            vec![
                to_fret(note(G1), 1, 2),
                to_fret(note(G1), 1, 2),
                fretted(BASS_STAFF, at(3, 0, 1), 3, 3),
            ],
        );
        assert_eq!(requires, [vec![], vec![0], vec![]]);
    }

    #[test]
    fn markings_tempos_and_clips_need_only_changes_of_the_same_one() {
        let staff = StaffId::new(PIANO_UPPER).unwrap();
        let key = |measure, fifths| Command::SetWrittenKey {
            staff,
            measure: bar(measure),
            key: KeySignature::new(fifths).unwrap(),
        };
        let tempo = |at, per_minute| Command::SetTempo {
            at: quarters(at),
            mark: TempoMark::quarter(rational(per_minute, 1)).unwrap(),
        };
        let clip = ClipId::new(CLIP).unwrap();
        let split = |frame| Command::SplitClip {
            clip,
            at: SourceFrame::new(frame),
        };
        let clef = |measure, clef| Command::SetClef {
            staff,
            position: at(measure, 0, 1),
            clef,
        };
        let loud = |measure, dynamic| Command::SetDynamic {
            staff,
            position: at(measure, 0, 1),
            voice: None,
            dynamic,
        };
        let requires = requirements(
            passage(None),
            vec![
                key(3, 1),
                key(5, 2),
                key(3, 2),
                tempo(8, 100),
                tempo(12, 110),
                tempo(8, 104),
                split(240_000),
                to_pitch(note(PIANO_C4), natural(Step::D, 4)),
                split(120_000),
                clef(6, Clef::Bass),
                clef(6, Clef::Treble),
                loud(7, Dynamic::P),
                loud(7, Dynamic::F),
                tempo(8, 108),
            ],
        );
        assert_eq!(
            requires,
            [
                vec![],
                vec![],
                vec![0],
                vec![],
                vec![],
                vec![3],
                vec![],
                // The note does not need the markings of its staff.
                vec![],
                vec![6],
                vec![],
                vec![9],
                vec![],
                vec![11],
                // The third tempo at one place needs the second, and the
                // first through it.
                vec![5],
            ]
        );
    }

    #[test]
    fn a_copy_needs_everything_it_reads_and_fills() {
        let requires = requirements(
            passage(None),
            vec![
                to_pitch(note(PIANO_C4), natural(Step::D, 4)),
                fretted(BASS_STAFF, at(7, 0, 1), 3, 3),
                fretted(BASS_STAFF, at(6, 0, 1), 3, 3),
                Command::CopyMeasures {
                    source: vec![bar(2)],
                    target_start: bar(7),
                    scope: CopyScope::AllParts,
                },
                fretted(BASS_STAFF, at(8, 0, 1), 3, 3),
            ],
        );
        assert_eq!(requires, [vec![], vec![], vec![], vec![0, 1], vec![]]);
    }

    #[test]
    fn a_copy_needs_what_it_reads_also_where_it_writes() {
        let upper = |measure, beat| Command::InsertNote {
            voice: slot(PIANO_UPPER),
            position: at(measure, beat, 1),
            value: quarter(),
            input: NoteInput::Pitched {
                written: natural(Step::G, 4),
            },
        };
        // Bar 1 moves into bar 2 while bar 2 moves into bar 3. The copy
        // replaces beats 1 and 2 of bar 2, and the last beat goes to bar 3.
        let requires = requirements(
            passage(None),
            vec![
                upper(1, 0),
                upper(2, 3),
                Command::CopyMeasures {
                    source: vec![bar(1), bar(2)],
                    target_start: bar(2),
                    scope: CopyScope::Parts(vec![part(PIANO)]),
                },
            ],
        );
        assert_eq!(requires, [vec![], vec![], vec![0, 1]]);

        // Without its last note, only the beats that change are altered in
        // bar 2. The copy still depends on the deletion.
        let mut desk = Desk::passage();
        let by_hand = desk.edit([upper(1, 0), upper(2, 3)]);
        let Outcome::Edited { results, .. } = &by_hand.outcome else {
            panic!("expected an edit");
        };
        let (last, _) = inserted(&results[1]);
        let requires = requirements(
            desk.service.snapshot().clone(),
            vec![
                Command::DeleteEvent {
                    event: EventRef::Existing(last),
                },
                Command::CopyMeasures {
                    source: vec![bar(1), bar(2)],
                    target_start: bar(2),
                    scope: CopyScope::Parts(vec![part(PIANO)]),
                },
            ],
        );
        assert_eq!(requires, [vec![], vec![0]]);
    }

    #[test]
    fn a_missing_prerequisite_names_everything_the_change_still_needs() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(
            work,
            [
                fretted(BASS_STAFF, at(3, 0, 1), 3, 3),
                tone(EventRef::Inserted(0), 2, 5),
                Command::ChangeDuration {
                    event: EventRef::Inserted(0),
                    value: half(),
                },
            ],
        );
        // The list of direct prerequisites leaves out the insertion, which the
        // chord tone needs anyway. The refusal names both.
        assert_eq!(desk.change(work, staged[2]).requires(), [staged[1]]);
        assert_eq!(
            desk.select(work, &staged[2..]),
            Err(WorkError::MissingPrerequisites {
                change: staged[2],
                missing: staged[..2].to_vec(),
            })
        );
    }

    /// A bass note on beat 1 of bar 3, then a pair tied over the next bar
    /// line. All three are C2 on string 3, fret 3.
    fn a_note_before_a_tied_pair(desk: &mut Desk) -> [NoteId; 3] {
        let receipt = desk.edit([bass_c2()]);
        let Outcome::Edited { results, .. } = &receipt.outcome else {
            panic!("expected an edit");
        };
        let alone = inserted(&results[0]).1;
        let (_, from, to) = tie_the_bass(desk);
        [alone, from, to]
    }

    #[test]
    fn a_command_that_changes_nothing_inside_a_change_needs_what_it_found() {
        // Between the two ends of the tie, a command sets the first note to
        // where an earlier change has put it: directly, or by a detour.
        let direct = |alone| vec![to_fret(alone, 3, 5)];
        let detour = |alone| vec![to_fret(alone, 3, 7), to_fret(alone, 3, 5)];
        for between in [direct, detour] {
            let mut desk = Desk::passage();
            let [alone, from, to] = a_note_before_a_tied_pair(&mut desk);
            let work = desk.work(everything());
            let first = desk.stage(work, [to_fret(alone, 3, 5)]);
            let mut pair = vec![to_fret(from, 3, 2)];
            pair.extend(between(alone));
            pair.push(to_fret(to, 3, 2));
            let commands = pair.len();
            let second = desk.stage(work, pair);
            assert_eq!(second.len(), 1);
            let joined = desk.change(work, second[0]);
            assert_eq!(joined.commands().len(), commands);
            assert_eq!(joined.requires(), first);

            // Alone it would move the first note, which the musician did not
            // choose.
            let main = desk.state();
            assert_eq!(
                desk.select(work, &second),
                Err(WorkError::MissingPrerequisites {
                    change: second[0],
                    missing: first.clone(),
                })
            );
            assert_eq!(desk.state(), main);
            assert_eq!(shown(&main.0, alone).2, Some(fingering(3, 3)));
            // The first change alone leaves the pair where it was.
            let proposal = desk.select(work, &first).unwrap();
            let candidate = desk.service.proposal(proposal).unwrap().candidate();
            let candidate = candidate.unwrap().clone();
            assert_eq!(shown(&candidate, alone).2, Some(fingering(3, 5)));
            assert_eq!(shown(&candidate, from).2, Some(fingering(3, 3)));
            // Both together give what the version shows.
            let proposal = desk.select(work, &[first[0], second[0]]).unwrap();
            let candidate = desk.service.proposal(proposal).unwrap().candidate();
            let version = desk.service.work(work).unwrap().candidate();
            assert_eq!(candidate.unwrap().score(), version.score());
        }
    }

    #[test]
    fn a_command_that_changes_nothing_inside_a_change_needs_the_note_it_names() {
        let mut desk = Desk::passage();
        let (_, from, to) = tie_the_bass(&mut desk);
        let work = desk.work(everything());
        // The version adds a note to the bar of the first tied note.
        let first = desk.stage(work, [bass_c2()]);
        let added = inserted(&desk.change(work, first[0]).results()[0]).1;
        let second = desk.stage(
            work,
            [to_fret(from, 3, 2), to_fret(added, 3, 3), to_fret(to, 3, 2)],
        );
        assert_eq!(second.len(), 1);
        assert_eq!(desk.change(work, second[0]).requires(), first);
        assert_eq!(
            desk.select(work, &second),
            Err(WorkError::MissingPrerequisites {
                change: second[0],
                missing: first,
            })
        );
    }

    #[test]
    fn a_change_of_two_commands_needs_every_earlier_change_in_its_measures() {
        let mut desk = Desk::passage();
        let [alone, from, to] = a_note_before_a_tied_pair(&mut desk);
        let work = desk.work(everything());
        // The first note sounds on beat 1 and the tied one on beat 4 of the
        // same bar. The rule is the same for two commands as for more.
        let staged = desk.stage(
            work,
            [to_fret(alone, 3, 5), to_fret(from, 3, 2), to_fret(to, 3, 2)],
        );
        assert_eq!(staged.len(), 2);
        assert_eq!(desk.change(work, staged[1]).commands().len(), 2);
        assert_eq!(desk.change(work, staged[1]).requires(), &staged[..1]);
    }

    #[test]
    fn references_count_the_commands_of_the_batch_within_a_joined_change_and_after_it() {
        let mut desk = Desk::passage();
        let (_, from, to) = tie_the_bass(&mut desk);
        let work = desk.work(everything());
        // The first move breaks the tie and the last one repairs it, so five
        // commands are one change. The fourth joins the second new note. The
        // sixth stands alone and joins the first.
        let staged = desk.stage(
            work,
            [
                to_fret(from, 3, 5),
                fretted(BASS_STAFF, at(5, 0, 1), 3, 0),
                fretted(BASS_STAFF, at(5, 1, 1), 3, 2),
                tone(EventRef::Inserted(2), 2, 4),
                to_fret(to, 3, 5),
                tone(EventRef::Inserted(1), 2, 5),
            ],
        );
        let sizes: Vec<usize> = staged
            .iter()
            .map(|&id| desk.change(work, id).commands().len())
            .collect();
        assert_eq!(sizes, [5, 1]);
        let candidate = desk.service.work(work).unwrap().candidate();
        let frets: Vec<Vec<Option<Fingering>>> = events(candidate, BASS_STAFF)[2..]
            .iter()
            .map(|event| event.notes().iter().map(|note| note.fingering()).collect())
            .collect();
        let stop = |string, fret| Some(fingering(string, fret));
        assert_eq!(frets, [[stop(3, 0), stop(2, 5)], [stop(3, 2), stop(2, 4)]]);
    }
}

mod selections {
    use librecompose_project_core::{CopyScope, GraceKind};

    use super::*;

    #[test]
    fn the_order_and_repetition_of_the_list_do_not_matter() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(
            work,
            [
                bass_c2(),
                tone(EventRef::Inserted(0), 2, 5),
                to_fret(note(G1), 1, 2),
            ],
        );
        let mixed = desk
            .select(work, &[staged[2], staged[1], staged[2], staged[0]])
            .unwrap();
        let proposal = desk.service.proposal(mixed).unwrap();
        assert_eq!(proposal.selection().unwrap().changes, staged);
        assert_eq!(
            proposal.candidate().unwrap().score(),
            desk.service.work(work).unwrap().candidate().score()
        );
    }

    #[test]
    fn a_selection_names_changes_of_its_own_version() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let a = desk.open(grant, Playability::Report);
        let b = desk.open(grant, Playability::Report);
        let in_a = desk.stage(a, [bass_c2()]);
        let in_b = desk.stage(b, [to_fret(note(G1), 1, 3)]);
        assert_eq!(desk.select(a, &[]), Err(WorkError::NothingSelected));
        assert_eq!(
            desk.select(a, &[in_a[0], in_b[0]]),
            Err(WorkError::UnknownChange(in_b[0]))
        );
    }

    /// Selects both changes after `commands` were applied by hand and undone.
    fn after_undone(commands: Vec<Command>) -> [Result<ProposalId, WorkError>; 2] {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        desk.edit(commands);
        desk.undo();
        [
            desk.select(work, &staged[..1]),
            desk.select(work, &staged[1..]),
        ]
    }

    #[test]
    fn a_filled_gap_stays_stale_after_undo() {
        // Beat 3 of the empty bass bar, which the insertion on beat 1 read.
        let [guitar, bass] = after_undone(vec![fretted(BASS_STAFF, at(3, 2, 1), 3, 3)]);
        assert!(guitar.is_ok());
        let Err(WorkError::BaseChanged { changed, .. }) = bass else {
            panic!("the gap was filled, got {bass:?}");
        };
        assert_eq!(changed, [cell(BASS_STAFF, 3)]);
    }

    #[test]
    fn a_retuned_guitar_stays_stale_after_undo() {
        let [guitar, bass] = after_undone(vec![drop_d()]);
        assert!(bass.is_ok());
        let Err(WorkError::BaseChanged { changed, .. }) = guitar else {
            panic!("the guitar was retuned, got {guitar:?}");
        };
        assert_eq!(changed, [Dependency::Instrument(part(GUITAR))]);
    }

    #[test]
    fn work_on_a_new_part_is_stale_once_the_part_went_and_came_back() {
        let mut desk = Desk::passage();
        let made = desk.edit([second_bass()]);
        let (second, voice) = added(&made);
        let work = desk.work(everything_and(second));
        let staged = desk.stage(work, [note_in_bar_two(voice)]);
        assert!(desk.select(work, &staged).is_ok());
        // Undo takes the part away and Redo brings back an equal one. The
        // work was made for a part that has gone since.
        desk.undo();
        desk.redo();
        assert_eq!(
            desk.select(work, &staged),
            Err(WorkError::BaseChanged {
                work,
                changed: vec![Dependency::Instrument(second)],
            })
        );
    }

    #[test]
    fn work_is_measured_against_the_snapshot_its_grant_was_issued_on() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        // The music changes before the version is opened.
        desk.edit([to_fret(note(G1), 1, 1)]);
        let work = desk.open(grant, Playability::Report);
        let version = desk.service.work(work).unwrap();
        assert_eq!(version.base().revision(), Revision::new(0));
        assert_eq!(shown(version.base(), note(G1)).1, 64);
        let staged = desk.stage(
            work,
            [
                bass_c2(),
                to_fret(note(G1), 1, 2),
                fretted(GUITAR_STAFF, at(1, 1, 1), 1, 3),
            ],
        );
        // Both guitar changes read the bar, which is named once.
        for stale in [&staged[1..2], &staged[1..]] {
            assert_eq!(
                desk.select(work, stale),
                Err(WorkError::BaseChanged {
                    work,
                    changed: vec![cell(GUITAR_STAFF, 1)],
                })
            );
        }
        assert!(desk.select(work, &staged[..1]).is_ok());

        // A grant issued now starts from the edited music, and what is staged
        // on it still carries the revision it started from.
        let later = desk.work(melody_and_bass());
        let staged = desk.stage(later, [to_fret(note(G1), 1, 2)]);
        let version = desk.service.work(later).unwrap();
        assert_eq!(shown(version.base(), note(G1)).1, 65);
        for project in [version.base(), version.candidate()] {
            assert_eq!(project.revision(), Revision::new(1));
        }
        assert!(desk.select(later, &staged).is_ok());
    }

    #[test]
    fn a_change_that_no_longer_fits_is_not_repeated() {
        let ornament = |measure, sequence| Command::InsertGraceNote {
            voice: slot(GUITAR_STAFF),
            position: at(measure, 0, 1),
            sequence,
            kind: GraceKind::Acciaccatura,
            value: quarter(),
            input: NoteInput::Fret {
                fingering: fingering(2, 1),
                key: g_major(),
            },
        };
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let staged = desk.stage(work, [ornament(1, 0), to_fret(note(G1), 1, 2)]);
        // By hand, bar 8 gets as many grace notes as one voice can hold.
        desk.edit((0..16_384).map(|sequence| ornament(8, sequence)));
        let full = desk.state();
        assert_eq!(
            desk.select(work, &staged[..1]),
            Err(WorkError::NotRepeatable {
                change: staged[0],
                reason: Some(Rejection::TooManyGraceEvents(slot(GUITAR_STAFF))),
            })
        );
        assert_eq!(desk.state(), full);
        assert!(desk.select(work, &staged[1..]).is_ok());
    }

    #[test]
    fn a_copy_of_all_parts_is_not_repeated_on_a_project_with_one_part_more() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let copy = Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(8),
            scope: CopyScope::AllParts,
        };
        let staged = desk.stage(work, [copy]);
        // By hand, a second bass with a note in bar 1.
        let made = desk.edit([Command::AddPart {
            instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
            staves: 1,
            voices_per_staff: 1,
        }]);
        let Outcome::Edited { results, .. } = &made.outcome else {
            panic!("expected an edit");
        };
        let CommandResult::PartAdded { ref staves, .. } = results[0] else {
            panic!("expected a part");
        };
        desk.edit([Command::InsertNote {
            voice: VoiceSlot::new(staves[0], VoiceNumber::new(1).unwrap()),
            position: at(1, 0, 1),
            value: quarter(),
            input: NoteInput::Fret {
                fingering: fingering(3, 3),
                key: g_major(),
            },
        }]);
        let main = desk.state();
        // The copy fills every part there is, so it read which parts there
        // are, and one more has come since. Repeated now, it would copy one
        // voice more than the version showed.
        assert_eq!(
            desk.select(work, &staged),
            Err(WorkError::BaseChanged {
                work,
                changed: vec![Dependency::ScoreStructure],
            })
        );
        assert_eq!(desk.state(), main);
    }

    #[test]
    fn a_review_approves_only_the_selection_it_was_made_for() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        let guitar = desk.select(work, &staged[..1]).unwrap();
        let review = desk.review(guitar);
        let both = desk.select(work, &staged).unwrap();
        assert_eq!(
            desk.submit(Action::Approve {
                proposal: both,
                review,
            }),
            Err(CommandError::ReviewMismatch {
                review,
                proposal: both,
            })
        );
        assert_eq!(desk.service.revision(), Revision::new(0));
        assert_eq!(desk.publish(both).unwrap().revision, Revision::new(1));
        // The first selection read music that the second one changed.
        assert!(matches!(
            desk.submit(Action::Approve {
                proposal: guitar,
                review,
            }),
            Err(CommandError::StaleProposal { .. })
        ));
    }

    #[test]
    fn a_selection_that_went_stale_can_no_longer_be_reviewed() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        let guitar = desk.select(work, &staged[..1]).unwrap();
        let bass = desk.select(work, &staged[1..]).unwrap();
        // By hand, another note in the bar that the guitar change read.
        desk.edit([fretted(GUITAR_STAFF, at(1, 1, 1), 1, 3)]);
        assert_eq!(
            desk.service.review(guitar, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal: guitar,
                changed: vec![cell(GUITAR_STAFF, 1)],
            })
        );
        // The bass change read nothing of it.
        assert_eq!(desk.publish(bass).unwrap().revision, Revision::new(2));
    }

    #[test]
    fn an_audition_plays_exactly_what_an_approval_would_publish_now() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let work = desk.open(grant, Playability::Report);
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        let guitar = desk.select(work, &staged[..1]).unwrap();
        let bass = desk.select(work, &staged[1..]).unwrap();
        let heard = desk.service.audition(guitar).unwrap().clone();
        assert_eq!(shown(&heard, note(G1)).1, 66);
        assert!(events(&heard, BASS_STAFF).is_empty());

        let approved = desk.publish(guitar).unwrap();
        assert_eq!(desk.service.snapshot().score(), heard.score());
        assert_eq!(
            desk.service.audition(guitar),
            Err(CommandError::ProposalConsumed {
                proposal: guitar,
                transaction: Some(transaction(&approved)),
            })
        );
        // The bass is still fresh. Its candidate holds the open E of the
        // guitar, but an approval would now keep the F sharp.
        assert_eq!(
            desk.service.audition(bass),
            Err(CommandError::AuditionNotCurrent {
                proposal: bass,
                base: Revision::new(0),
                current: Revision::new(1),
            })
        );
        let again = desk.select(work, &staged[1..]).unwrap();
        let heard = desk.service.audition(again).unwrap().clone();
        assert_eq!(shown(&heard, note(G1)).1, 66);
        assert_eq!(events(&heard, BASS_STAFF).len(), 1);
        desk.service.revoke_grant(grant).unwrap();
        assert_eq!(
            desk.service.audition(again),
            Err(CommandError::GrantRevoked(grant))
        );
    }

    #[test]
    fn a_discarded_version_withdraws_its_open_selections() {
        let mut desk = Desk::passage();
        let work = desk.work(melody_and_bass());
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        let guitar = desk.select(work, &staged[..1]).unwrap();
        let bass = desk.select(work, &staged[1..]).unwrap();
        let seen = desk.review(guitar);
        let approve = |review| Action::Approve {
            proposal: guitar,
            review,
        };
        let approved = desk.submit(approve(seen)).unwrap();
        let review = desk.review(bass);
        desk.service.discard_work(work).unwrap();
        let discarded = CommandError::ProposalDiscarded(bass);
        assert_eq!(desk.service.audition(bass), Err(discarded.clone()));
        assert_eq!(
            desk.submit(Action::Approve {
                proposal: bass,
                review,
            }),
            Err(discarded)
        );
        // What was published stays published.
        assert_eq!(desk.service.revision(), Revision::new(1));
        assert_eq!(desk.undo_stack(), [transaction(&approved)]);
        // Its selection was not withdrawn: it still says what it published.
        assert_eq!(
            desk.submit(approve(seen)),
            Err(CommandError::ProposalConsumed {
                proposal: guitar,
                transaction: Some(transaction(&approved)),
            })
        );
    }
}

mod grants {
    use super::*;

    #[test]
    fn an_approval_still_asks_the_grant_first_about_a_staff_that_is_gone() {
        // A grant of proposals over the piano, as before work versions. Its
        // delegate proposes another pitch in the lower staff.
        let mut desk = Desk::passage();
        let piano = vec![Target::Measures {
            part: part(PIANO),
            measures: (1..=8).map(bar).collect(),
        }];
        let grant = desk.service.grant(piano).unwrap();
        let request = desk.request(Action::Propose {
            commands: vec![to_pitch(note(PIANO_C3), natural(Step::D, 3))],
            playability: Playability::Report,
        });
        let receipt = desk.service.delegate(grant).submit(request).unwrap();
        let Outcome::Proposed { proposal } = receipt.outcome else {
            panic!("expected a proposal, got {receipt:?}");
        };
        let review = desk.review(proposal);

        // By hand, the lower staff goes. The grant covers no staff that is
        // gone, and that is the answer, before the proposal counts as stale.
        desk.edit([Command::DeleteStaff {
            staff: StaffId::new(PIANO_LOWER).unwrap(),
        }]);
        assert_eq!(
            desk.submit(Action::Approve { proposal, review }),
            Err(CommandError::OutOfScope {
                grant,
                dependency: cell(PIANO_LOWER, 2),
            })
        );
    }

    #[test]
    fn music_in_a_staff_that_the_version_added_is_selected_with_the_staff() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let added = desk.stage(
            work,
            [Command::AddStaff {
                part: part(PIANO),
                voices: 1,
            }],
        );
        let CommandResult::StaffAdded { staff, .. } = desk.change(work, added[0]).results()[0]
        else {
            panic!("expected a staff");
        };
        // The grant covers every voice of the piano in bar 1, also this one.
        let melody = Command::InsertNote {
            voice: VoiceSlot::new(staff, VoiceNumber::new(1).unwrap()),
            position: at(1, 0, 1),
            value: quarter(),
            input: NoteInput::Pitched {
                written: natural(Step::C, 4),
            },
        };
        let filled = desk.stage(work, [melody]);
        assert_eq!(desk.change(work, filled[0]).requires(), added);

        let both = [added[0], filled[0]];
        let proposal = desk.select(work, &both).unwrap();
        let receipt = desk.publish(proposal).unwrap();
        assert_eq!(receipt.revision, Revision::new(1));
        let version = desk.service.work(work).unwrap().candidate().clone();
        assert_eq!(desk.service.snapshot().score(), version.score());
        assert_eq!(desk.undo_stack().len(), 1);
    }

    #[test]
    fn a_narrower_grant_revokes_earlier_reviews_and_never_widens_again() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let work = desk.open(grant, Playability::Report);
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        let guitar = desk.select(work, &staged[..1]).unwrap();
        let bass = desk.select(work, &staged[1..]).unwrap();
        let old = [desk.review(guitar), desk.review(bass)];
        let visible = |desk: &mut Desk| -> Vec<PartId> {
            let view = desk.delegate(work).view(Some(work)).unwrap();
            view.music.iter().map(|entry| entry.part).collect()
        };
        assert_eq!(visible(&mut desk), [part(GUITAR), part(BASS)]);

        let only_guitar = vec![Target::Measures {
            part: part(GUITAR),
            measures: vec![bar(1)],
        }];
        let only_guitar = WorkScope {
            read: only_guitar.clone(),
            edit: only_guitar,
        };
        desk.service.narrow_grant(grant, &only_guitar).unwrap();
        assert_eq!(visible(&mut desk), [part(GUITAR)]);
        for (proposal, review) in [guitar, bass].into_iter().zip(old) {
            assert_eq!(
                desk.submit(Action::Approve { proposal, review }),
                Err(CommandError::ReviewRevoked(review))
            );
        }
        // What the grant still covers can be reviewed again. The rest cannot
        // be published, selected or staged.
        let outside = CommandError::OutOfScope {
            grant,
            dependency: cell(BASS_STAFF, 3),
        };
        assert_eq!(desk.publish(bass), Err(outside.clone()));
        assert_eq!(
            desk.select(work, &staged[1..]),
            Err(WorkError::from(outside.clone()))
        );
        // Asking for more than before adds nothing.
        let more = WorkScope {
            read: everything(),
            edit: everything(),
        };
        desk.service.narrow_grant(grant, &more).unwrap();
        assert_eq!(visible(&mut desk), [part(GUITAR)]);
        assert_eq!(
            desk.try_stage(work, [fretted(BASS_STAFF, at(3, 1, 1), 3, 5)]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        assert_eq!(desk.publish(guitar).unwrap().revision, Revision::new(1));
        assert_eq!(desk.undo_stack().len(), 1);
    }

    #[test]
    fn a_narrower_grant_can_keep_an_edit_without_a_read_and_with_staged_references() {
        let mut desk = Desk::passage();
        let guitar = Target::Measures {
            part: part(GUITAR),
            measures: vec![bar(2)],
        };
        let grant = desk.grant(vec![guitar.clone()]);
        let work = desk.open(grant, Playability::Report);
        let mut changes = desk.stage(
            work,
            [
                fretted(GUITAR_STAFF, at(2, 0, 1), 1, 0),
                tone(EventRef::Inserted(0), 2, 5),
            ],
        );
        let CommandResult::NoteInserted { note, .. } = desk.change(work, changes[0]).results()[0]
        else {
            panic!("expected a note");
        };
        changes.extend(desk.stage(work, [to_fret(note, 1, 2)]));
        let proposal = desk.select(work, &changes).unwrap();
        let old_review = desk.review(proposal);

        let narrower = WorkScope {
            read: vec![],
            edit: vec![guitar],
        };
        desk.service.narrow_grant(grant, &narrower).unwrap();
        let current = desk.service.work(work).unwrap().revision();
        assert!(
            desk.delegate(work)
                .view(Some(work))
                .unwrap()
                .music
                .is_empty()
        );
        assert_eq!(
            desk.submit(Action::Approve {
                proposal,
                review: old_review
            }),
            Err(CommandError::ReviewRevoked(old_review))
        );
        let selected = desk.delegate(work).select(work, current, &changes).unwrap();
        assert_eq!(
            desk.service.proposal(proposal).unwrap().candidate(),
            desk.service.proposal(selected).unwrap().candidate()
        );
        desk.publish(proposal).unwrap();
        let notes: Vec<_> = desk
            .service
            .snapshot()
            .describe_notes()
            .filter(|note| note.part == part(GUITAR) && note.position.measure() == bar(2))
            .filter_map(|note| note.midi())
            .collect();
        assert_eq!(notes, [66, 64]);
        assert_eq!(desk.undo_stack().len(), 1);
    }

    #[test]
    fn narrowing_checks_an_edit_target_even_when_the_command_wrote_nothing() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let work = desk.open(grant, Playability::Report);
        let changes = desk.stage(work, [to_fret(note(G1), 1, 0), bass_c2()]);
        assert_eq!(changes.len(), 2);
        assert!(desk.change(work, changes[0]).effect().writes.is_empty());
        let proposal = desk.select(work, &changes).unwrap();
        let narrow = WorkScope {
            read: melody_and_bass(),
            edit: vec![Target::Measures {
                part: part(BASS),
                measures: vec![bar(3)],
            }],
        };
        desk.service.narrow_grant(grant, &narrow).unwrap();
        let before = desk.state();
        let outside = CommandError::OutOfScope {
            grant,
            dependency: cell(GUITAR_STAFF, 1),
        };
        assert_eq!(
            desk.select(work, &changes),
            Err(WorkError::from(outside.clone()))
        );
        assert_eq!(desk.publish(proposal), Err(outside));
        assert_eq!(desk.state(), before);
        assert_eq!(desk.service.revision(), Revision::new(0));

        let allowed = desk.select(work, &changes[1..]).unwrap();
        assert_eq!(desk.publish(allowed).unwrap().revision, Revision::new(1));
        assert_eq!(desk.undo_stack().len(), 1);
    }

    #[test]
    fn a_narrower_grant_may_keep_the_source_of_a_clip_through_another_track() {
        let project = passage(None);
        let source = SourceId::new(TAKE).unwrap();
        let original = TrackId::new(TRACK).unwrap();
        let backup = TrackId::new(TRACK + 10).unwrap();
        let range = SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap();
        let backup_clip = Clip::new(
            ClipId::new(CLIP + 10).unwrap(),
            source,
            range,
            Anchor::Beat(quarters(0)),
        );
        let media = Media::new(
            project.media().sources().iter().cloned(),
            [
                project.media().track(original).unwrap().clone(),
                Track::new(backup, [backup_clip]).unwrap(),
            ],
        )
        .unwrap();
        let project = Project::with_media(
            project.id(),
            project.timeline().clone(),
            project.score().cloned(),
            media,
        )
        .unwrap();
        let mut desk = Desk::start(project);
        let initial = WorkScope {
            read: vec![Target::Track(original), Target::Track(backup)],
            edit: vec![Target::Track(original)],
        };
        let grant = desk.service.grant_work(&initial).unwrap();
        let work = desk.open(grant, Playability::Report);
        let changes = desk.stage(
            work,
            [Command::AddClip {
                track: original,
                source,
                range,
                anchor: Anchor::Beat(quarters(4)),
                link: None,
            }],
        );
        let proposal = desk.select(work, &changes).unwrap();
        desk.service
            .narrow_grant(
                grant,
                &WorkScope {
                    read: vec![Target::Track(backup)],
                    edit: initial.edit,
                },
            )
            .unwrap();
        desk.select(work, &changes).unwrap();
        assert_eq!(desk.publish(proposal).unwrap().revision, Revision::new(1));
        assert_eq!(
            desk.service
                .snapshot()
                .media()
                .track(original)
                .unwrap()
                .clips()
                .len(),
            2
        );
    }

    #[test]
    fn narrow_source_occurrences_must_keep_every_pass_to_copy_the_bar() {
        use librecompose_project_core::CopyScope;

        let order = [1, 2, 1, 2, 3, 4, 5, 6, 7, 8];
        let mut desk = Desk::start(passage(Some(&order)));
        let guitar_bars = |number| {
            vec![Target::Measures {
                part: part(GUITAR),
                measures: vec![bar(number)],
            }]
        };
        let grant = desk
            .service
            .grant_work(&WorkScope {
                read: guitar_bars(1),
                edit: guitar_bars(2),
            })
            .unwrap();
        let work = desk.open(grant, Playability::Report);
        let changes = desk.stage(
            work,
            [Command::CopyMeasures {
                source: vec![bar(1)],
                target_start: bar(2),
                scope: CopyScope::Parts(vec![part(GUITAR)]),
            }],
        );
        let source_passes = |passes: &[u32]| WorkScope {
            read: vec![Target::Occurrences {
                part: part(GUITAR),
                occurrences: passes
                    .iter()
                    .map(|&pass| Occurrence::new(bar(1), pass).unwrap())
                    .collect(),
            }],
            edit: guitar_bars(2),
        };

        desk.service
            .narrow_grant(grant, &source_passes(&[1, 2]))
            .unwrap();
        let proposal = desk.select(work, &changes).unwrap();
        desk.service
            .narrow_grant(grant, &source_passes(&[2]))
            .unwrap();
        let before = desk.state();
        let outside = CommandError::OutOfScope {
            grant,
            dependency: cell(GUITAR_STAFF, 1),
        };
        assert_eq!(
            desk.select(work, &changes),
            Err(WorkError::from(outside.clone()))
        );
        assert_eq!(desk.publish(proposal), Err(outside));
        assert_eq!(desk.state(), before);
        assert_eq!(desk.service.revision(), Revision::new(0));
    }

    #[test]
    fn a_revoked_grant_closes_the_approval_of_its_selections() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let work = desk.open(grant, Playability::Report);
        let staged = desk.stage(work, [to_fret(note(G1), 1, 2), bass_c2()]);
        let guitar = desk.select(work, &staged[..1]).unwrap();
        let bass = desk.select(work, &staged[1..]).unwrap();
        let review = desk.review(guitar);
        let approve = desk.request(Action::Approve {
            proposal: guitar,
            review,
        });
        let approved = desk.service.submit(approve.clone()).unwrap();
        let late = desk.review(bass);
        desk.service.revoke_grant(grant).unwrap();
        assert_eq!(
            desk.submit(Action::Approve {
                proposal: bass,
                review: late,
            }),
            Err(CommandError::GrantRevoked(grant))
        );
        // Nothing is staged or selected under it either, and this is said
        // before that the published change is stale.
        let revoked = WorkError::from(CommandError::GrantRevoked(grant));
        assert_eq!(desk.try_stage(work, [bass_c2()]), Err(revoked.clone()));
        assert_eq!(desk.select(work, &staged[1..]), Err(revoked.clone()));
        assert_eq!(desk.select(work, &staged[..1]), Err(revoked));
        // A lost reply to the earlier approval is still answered.
        assert_eq!(desk.service.submit(approve), Ok(approved));
        assert_eq!(desk.service.revision(), Revision::new(1));
    }

    #[test]
    fn a_shared_note_needs_every_pass_in_one_grant() {
        // Bars 1 and 2 play twice, then the rest once.
        let order = [1, 2, 1, 2, 3, 4, 5, 6, 7, 8];
        let pass = |number| Occurrence::new(bar(1), number).unwrap();
        let on = |occurrences: Vec<Occurrence>| Target::Occurrences {
            part: part(GUITAR),
            occurrences,
        };
        let edit = || [to_fret(note(G1), 1, 2)];

        let mut desk = Desk::start(passage(Some(&order)));
        for refused in [vec![on(vec![pass(1)])], vec![on(vec![pass(2)])]] {
            let grant = desk.grant(refused);
            let work = desk.open(grant, Playability::Report);
            assert_eq!(
                desk.try_stage(work, edit()),
                Err(WorkError::OutOfScope { command: 0 })
            );
        }
        // The bar has no third pass.
        let missing = desk.grant(vec![on(vec![pass(1), pass(3)])]);
        let work = desk.open(missing, Playability::Report);
        assert!(desk.try_stage(work, edit()).is_err());

        // Both passes for the same part, listed apart in one grant.
        let work = desk.work(vec![on(vec![pass(1)]), on(vec![pass(2)])]);
        let staged = desk.stage(work, edit());
        assert_eq!(
            desk.change(work, staged[0]).effect().occurrences,
            [pass(1), pass(2)]
        );
        let proposal = desk.select(work, &staged).unwrap();
        assert_eq!(desk.publish(proposal).unwrap().revision, Revision::new(1));
    }
}

/// What a grant has to cover for each command.
mod rights {
    use std::collections::HashSet;
    use std::mem::discriminant;

    use librecompose_project_core::{
        BarlineEnd, BarlineStart, Clef, CopyScope, Dynamic, GraceEventId, GraceKind,
        MeasureFormPlacement, MeasureKind, PercussionKit, PercussionSound, PercussionSoundId,
        RepeatCount, RepeatMarker,
    };

    use super::*;

    /// A command with the targets it needs.
    struct Row {
        command: Command,
        /// The edit targets for what it names. Without any one of them it does
        /// not run.
        names: Vec<Target>,
        /// The edit targets for what else it changes, which only running it
        /// shows.
        writes: Vec<Target>,
        /// The read targets for what it takes or what its refusal describes.
        reads: Vec<Target>,
    }

    fn row(command: Command, names: impl Into<Vec<Target>>) -> Row {
        Row {
            command,
            names: names.into(),
            writes: vec![],
            reads: vec![],
        }
    }

    fn bars(part: PartId, numbers: impl IntoIterator<Item = u128>) -> Target {
        Target::Measures {
            part,
            measures: numbers.into_iter().map(bar).collect(),
        }
    }

    /// The targets without what `right` covers.
    fn without(targets: &[Target], right: &Target) -> Vec<Target> {
        let mut left = targets.to_vec();
        left.retain(|target| target != right);
        for target in &mut left {
            if let (
                Target::Measures { part, measures },
                Target::Measures {
                    part: other,
                    measures: taken,
                },
            ) = (target, right)
                && part == other
            {
                measures.retain(|measure| !taken.contains(measure));
            }
        }
        left
    }

    /// The passage with something for every command to act on.
    struct Workshop {
        desk: Desk,
        grace: GraceEventId,
        /// Two tied bass notes in bars 3 and 4, and two that a tie could join
        /// in bars 6 and 7.
        bass: [NoteId; 4],
        drums: PartId,
        kit: StaffId,
        hit: NoteId,
        /// A clip that is linked to bar 2.
        linked: ClipId,
    }

    fn sound(number: u128) -> PercussionSoundId {
        PercussionSoundId::new(number).unwrap()
    }

    fn results(receipt: Receipt) -> Vec<CommandResult> {
        match receipt.outcome {
            Outcome::Edited { results, .. } => results,
            other => panic!("expected an edit, got {other:?}"),
        }
    }

    fn workshop() -> Workshop {
        let mut desk = Desk::passage();
        let neck = StaffId::new(GUITAR_STAFF).unwrap();
        let kit = PercussionKit::new([
            PercussionSound::new(sound(0x9A01), "kick", Some(36)).unwrap(),
            PercussionSound::new(sound(0x9A02), "snare", Some(38)).unwrap(),
        ])
        .unwrap();
        let bass = |measure, beat| fretted(BASS_STAFF, at(measure, beat, 1), 3, 3);
        let made = results(desk.edit([
            bass(3, 3),
            bass(4, 0),
            Command::AddTie {
                from: NoteRef::Inserted(0),
                to: NoteRef::Inserted(1),
            },
            bass(6, 3),
            bass(7, 0),
            Command::InsertGraceNote {
                voice: slot(GUITAR_STAFF),
                position: at(1, 0, 1),
                sequence: 0,
                kind: GraceKind::Acciaccatura,
                value: quarter(),
                input: NoteInput::Fret {
                    fingering: fingering(2, 1),
                    key: g_major(),
                },
            },
            Command::SetClef {
                staff: neck,
                position: at(5, 0, 1),
                clef: Clef::Bass,
            },
            Command::SetWrittenKey {
                staff: neck,
                measure: bar(1),
                key: g_major(),
            },
            Command::SetDynamic {
                staff: neck,
                position: at(1, 0, 1),
                voice: None,
                dynamic: Dynamic::P,
            },
            Command::SetWrittenTempo {
                position: at(1, 0, 1),
                mark: TempoMark::quarter(rational(120, 1)).unwrap(),
            },
            Command::AddClip {
                track: TrackId::new(TRACK).unwrap(),
                source: SourceId::new(TAKE).unwrap(),
                range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(4_800)).unwrap(),
                anchor: Anchor::Beat(quarters(4)),
                link: Some(Occurrence::new(bar(2), 1).unwrap()),
            },
            Command::AddPart {
                instrument: InstrumentAssignment::percussion(kit),
                staves: 1,
                voices_per_staff: 1,
            },
        ]));
        let bass = [0, 1, 3, 4].map(|index| inserted(&made[index]).1);
        let CommandResult::GraceNoteInserted { grace, .. } = made[5] else {
            panic!("expected a grace note, got {:?}", made[5]);
        };
        let CommandResult::ClipAdded { clip: linked, .. } = made[10] else {
            panic!("expected a clip, got {:?}", made[10]);
        };
        let CommandResult::PartAdded {
            part: drums,
            ref staves,
        } = made[11]
        else {
            panic!("expected a part, got {:?}", made[11]);
        };
        let kit = staves[0];
        let made = results(desk.edit([Command::InsertNote {
            voice: VoiceSlot::new(kit, VoiceNumber::new(1).unwrap()),
            position: at(1, 0, 1),
            value: quarter(),
            input: NoteInput::Percussion {
                sound: sound(0x9A01),
            },
        }]));
        Workshop {
            desk,
            grace,
            bass,
            drums,
            kit,
            hit: inserted(&made[0]).1,
            linked,
        }
    }

    impl Workshop {
        /// A grant over the whole project.
        fn whole(&self) -> Vec<Target> {
            let mut targets = everything();
            targets.extend([
                bars(self.drums, 1..=8),
                Target::Instrument(self.drums),
                Target::StaffMarkings(self.kit),
            ]);
            targets
        }

        /// One row for every command.
        fn rows(&self) -> Vec<Row> {
            let (guitar, piano, bass) = (part(GUITAR), part(PIANO), part(BASS));
            let neck = StaffId::new(GUITAR_STAFF).unwrap();
            let track = TrackId::new(TRACK).unwrap();
            let clip = ClipId::new(CLIP).unwrap();
            let g1_event = EventRef::Existing(event(G1_EVENT));
            let stop = NoteInput::Fret {
                fingering: fingering(3, 2),
                key: g_major(),
            };
            let mark = TempoMark::quarter(rational(90, 1)).unwrap();
            let three = OrdinaryLength::new(rational(3, 1)).unwrap();
            let all_staves: Vec<StaffId> = [GUITAR_STAFF, PIANO_UPPER, PIANO_LOWER, BASS_STAFF]
                .map(|staff| StaffId::new(staff).unwrap())
                .into_iter()
                .chain([self.kit])
                .collect();
            let markings = || [Target::StaffMarkings(neck)];
            let clips = || [Target::Track(track)];
            vec![
                row(bass_c2_at(5), [bars(bass, [5])]),
                row(
                    Command::InsertRest {
                        voice: slot(PIANO_LOWER),
                        position: at(4, 0, 1),
                        value: quarter(),
                    },
                    [bars(piano, [4])],
                ),
                row(
                    Command::InsertGraceNote {
                        voice: slot(GUITAR_STAFF),
                        position: at(2, 0, 1),
                        sequence: 0,
                        kind: GraceKind::Appoggiatura,
                        value: quarter(),
                        input: stop,
                    },
                    [bars(guitar, [2])],
                ),
                row(
                    Command::DeleteGraceEvent { grace: self.grace },
                    [bars(guitar, [1])],
                ),
                row(
                    Command::AddChordTone {
                        event: g1_event,
                        input: stop,
                    },
                    [bars(guitar, [1])],
                ),
                row(
                    Command::ChangeDuration {
                        event: g1_event,
                        value: half(),
                    },
                    [bars(guitar, [1])],
                ),
                row(
                    Command::DeleteEvent { event: g1_event },
                    [bars(guitar, [1])],
                ),
                row(to_fret(note(G1), 1, 2), [bars(guitar, [1])]),
                row(
                    to_pitch(note(PIANO_C4), natural(Step::D, 4)),
                    [bars(piano, [2])],
                ),
                row(
                    Command::ChangeAccidental {
                        note: note(PIANO_C4),
                        alteration: Alteration::Sharp,
                        string: None,
                    },
                    [bars(piano, [2])],
                ),
                row(
                    Command::DeleteNote {
                        note: note(PIANO_C4),
                    },
                    [bars(piano, [2])],
                ),
                row(
                    Command::ChangePercussionSound {
                        note: self.hit,
                        sound: sound(0x9A02),
                    },
                    [bars(self.drums, [1])],
                ),
                row(
                    Command::AddTie {
                        from: NoteRef::Existing(self.bass[2]),
                        to: NoteRef::Existing(self.bass[3]),
                    },
                    [bars(bass, [6]), bars(bass, [7])],
                ),
                row(
                    Command::RemoveTie {
                        from: self.bass[0],
                        to: self.bass[1],
                    },
                    [bars(bass, [3]), bars(bass, [4])],
                ),
                row(
                    Command::SetClef {
                        staff: neck,
                        position: at(6, 0, 1),
                        clef: Clef::Treble,
                    },
                    markings(),
                ),
                row(
                    Command::RemoveClef {
                        staff: neck,
                        position: at(5, 0, 1),
                    },
                    markings(),
                ),
                row(
                    Command::SetWrittenKey {
                        staff: neck,
                        measure: bar(3),
                        key: KeySignature::new(2).unwrap(),
                    },
                    markings(),
                ),
                row(
                    Command::RemoveWrittenKey {
                        staff: neck,
                        measure: bar(1),
                    },
                    markings(),
                ),
                row(
                    Command::SetDynamic {
                        staff: neck,
                        position: at(3, 0, 1),
                        voice: None,
                        dynamic: Dynamic::F,
                    },
                    markings(),
                ),
                row(
                    Command::RemoveDynamic {
                        staff: neck,
                        position: at(1, 0, 1),
                        voice: None,
                    },
                    markings(),
                ),
                row(
                    Command::SetTempo {
                        at: quarters(8),
                        mark,
                    },
                    [Target::Tempo],
                ),
                row(Command::RemoveTempo { at: quarters(16) }, [Target::Tempo]),
                row(
                    Command::ChangeForm {
                        order: (1..=8).chain([8]).map(bar).collect(),
                    },
                    [Target::Form],
                ),
                row(
                    Command::SetWrittenTempo {
                        position: at(5, 0, 1),
                        mark,
                    },
                    [Target::Grid],
                ),
                row(
                    Command::RemoveWrittenTempo {
                        position: at(1, 0, 1),
                    },
                    [Target::Grid],
                ),
                row(
                    Command::SetRepeatMarkers {
                        marker: RepeatMarker::new(
                            bar(4),
                            BarlineStart::Normal,
                            BarlineEnd::RepeatEnd {
                                times: RepeatCount::TWICE,
                            },
                            None,
                        ),
                    },
                    [Target::Grid],
                ),
                row(
                    Command::InsertMeasure {
                        before: None,
                        length: three,
                        time_signature: None,
                        kind: MeasureKind::Regular,
                        form: MeasureFormPlacement::GridOnly,
                    },
                    [Target::Grid],
                ),
                Row {
                    // A shorter bar 2 would cut the whole note of the piano,
                    // so the reason of a refusal describes the bar.
                    reads: all_staves
                        .iter()
                        .map(|&staff| Target::StaffMarkings(staff))
                        .chain([guitar, piano, bass, self.drums].map(|part| bars(part, [8])))
                        .collect(),
                    // The form plays the bar, so what follows it moves.
                    writes: vec![Target::Form],
                    ..row(
                        Command::SetMeasureLength {
                            measure: bar(8),
                            length: three,
                            time_signature: None,
                            kind: MeasureKind::Regular,
                        },
                        [Target::Grid],
                    )
                },
                // A bar goes with its place in the form and with all the
                // music and markings it can hold, whether it holds any or not.
                row(Command::DeleteMeasure { measure: bar(7) }, {
                    let mut names = vec![Target::Grid, Target::Form];
                    names.extend([guitar, piano, bass, self.drums].map(|part| bars(part, [7])));
                    names.extend(all_staves.iter().map(|&staff| Target::StaffMarkings(staff)));
                    names
                }),
                row(
                    Command::AddPart {
                        instrument: InstrumentAssignment::piano(),
                        staves: 1,
                        voices_per_staff: 1,
                    },
                    [Target::ScoreStructure],
                ),
                // So does a part, with its instrument.
                row(
                    Command::DeletePart { part: self.drums },
                    [
                        Target::ScoreStructure,
                        Target::Instrument(self.drums),
                        bars(self.drums, 1..=8),
                        Target::StaffMarkings(self.kit),
                    ],
                ),
                row(
                    Command::AddStaff {
                        part: piano,
                        voices: 1,
                    },
                    [Target::ScoreStructure],
                ),
                // And a staff. Targets name parts, so its bars are those of
                // the piano.
                row(
                    Command::DeleteStaff {
                        staff: StaffId::new(PIANO_LOWER).unwrap(),
                    },
                    [
                        Target::ScoreStructure,
                        bars(piano, 1..=8),
                        Target::StaffMarkings(StaffId::new(PIANO_LOWER).unwrap()),
                    ],
                ),
                row(
                    Command::AddVoice {
                        staff: neck,
                        voice: VoiceNumber::new(2).unwrap(),
                    },
                    [Target::ScoreStructure],
                ),
                Row {
                    // A take is known through a track that plays it.
                    reads: clips().to_vec(),
                    ..row(
                        Command::AddClip {
                            track,
                            source: SourceId::new(TAKE).unwrap(),
                            range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(480))
                                .unwrap(),
                            anchor: Anchor::Beat(quarters(0)),
                            link: None,
                        },
                        clips(),
                    )
                },
                row(
                    Command::SplitClip {
                        clip,
                        at: SourceFrame::new(240_000),
                    },
                    clips(),
                ),
                row(Command::UnlinkClip { clip: self.linked }, clips()),
                row(
                    Command::RemapPercussion {
                        part: self.drums,
                        sound: sound(0x9A02),
                        midi: Some(40),
                    },
                    [Target::Instrument(self.drums)],
                ),
                Row {
                    // It can list any note that does not fit.
                    reads: (1..=8).map(|number| bars(guitar, [number])).collect(),
                    ..row(drop_d(), [Target::Instrument(guitar)])
                },
                Row {
                    reads: vec![bars(piano, [2])],
                    ..row(
                        Command::CopyMeasures {
                            source: vec![bar(2)],
                            target_start: bar(7),
                            scope: CopyScope::Parts(vec![piano]),
                        },
                        [bars(piano, [7])],
                    )
                },
            ]
        }
    }

    #[test]
    fn a_kit_loses_a_sound_only_under_a_grant_that_reads_all_its_bars() {
        // The kick loses its MIDI number, so the one hit of the kit in bar 1
        // can no longer play. Where the version promises playable notes, the
        // refusal names the hit. Whether there is one must not decide the
        // answer for a holder that cannot read it.
        let silent = |drums, number| Command::RemapPercussion {
            part: drums,
            sound: sound(number),
            midi: None,
        };
        let Workshop {
            mut desk,
            drums,
            hit,
            ..
        } = workshop();
        let kit = vec![Target::Instrument(drums)];
        let reading = |bars_read: Vec<Target>| WorkScope {
            read: [kit.clone(), bars_read].concat(),
            edit: kit.clone(),
        };
        // The kit alone, and with the bar of the hit: the same answer for the
        // kick that is played and for the snare that is not.
        for bars_read in [vec![], vec![bars(drums, [1])]] {
            let grant = desk.service.grant_work(&reading(bars_read)).unwrap();
            let work = desk.open(grant, Playability::Require);
            for number in [0x9A01, 0x9A02] {
                assert_eq!(
                    desk.try_stage(work, [silent(drums, number)]),
                    Err(WorkError::OutOfScope { command: 0 })
                );
            }
        }

        // With every bar of the kit, the refusal names the hit, and the
        // unused snare can go.
        let grant = desk
            .service
            .grant_work(&reading(vec![bars(drums, 1..=8)]))
            .unwrap();
        let work = desk.open(grant, Playability::Require);
        let refused = desk.try_stage(work, [silent(drums, 0x9A01)]);
        let Err(WorkError::Command(reason)) = &refused else {
            panic!("expected a reason, got {refused:?}");
        };
        let CommandError::Unplayable { notes, .. } = &**reason else {
            panic!("expected unplayable notes, got {reason:?}");
        };
        let named: Vec<NoteId> = notes.iter().map(|named| named.source.note).collect();
        assert_eq!(named, [hit]);
        assert_eq!(desk.stage(work, [silent(drums, 0x9A02)]).len(), 1);
    }

    #[test]
    fn what_a_version_added_stands_in_the_way_of_no_length_tuning_or_sound() {
        // Each of the three reads all the music it could describe. No target
        // names the new measure or the new staff, and both hide nothing.
        let additions = [
            Command::InsertMeasure {
                before: None,
                length: OrdinaryLength::new(rational(4, 1)).unwrap(),
                time_signature: None,
                kind: MeasureKind::Regular,
                form: MeasureFormPlacement::GridOnly,
            },
            Command::AddStaff {
                part: part(PIANO),
                voices: 1,
            },
        ];
        for number in 0..3 {
            let mut workshop = workshop();
            let work = workshop.desk.work(workshop.whole());
            let staged = workshop.desk.stage(work, additions.clone());
            let made = workshop.desk.change(work, staged[0]).results();
            let CommandResult::MeasureInserted { measure } = made[0] else {
                panic!("expected a measure, got {made:?}");
            };
            let command = match number {
                0 => Command::SetMeasureLength {
                    measure,
                    length: OrdinaryLength::new(rational(3, 1)).unwrap(),
                    time_signature: None,
                    kind: MeasureKind::Regular,
                },
                1 => drop_d(),
                _ => Command::RemapPercussion {
                    part: workshop.drums,
                    sound: sound(0x9A02),
                    midi: None,
                },
            };
            assert_eq!(
                workshop.desk.try_stage(work, [command.clone()]),
                Ok(WorkRevision::new(2)),
                "{command:?}"
            );
        }
    }

    #[test]
    fn delegated_work_distinguishes_all_trusted_local_command_kinds() {
        use librecompose_project_core::{
            FrettedArticulation, FrettedBend, FrettedVibrato, MeasureRef, RepeatSection,
            RepeatSectionKind, SectionLabel, SongMetadata, TransitionKind,
        };

        let mut fixture = workshop();
        let other = inserted(
            &results(
                fixture
                    .desk
                    .edit([fretted(GUITAR_STAFF, at(1, 1, 1), 1, 2)]),
            )[0],
        )
        .1;
        let note = note(G1);
        let closed = [
            Command::SetSongMetadata {
                metadata: SongMetadata::new("Song", "Artist", "Author").unwrap(),
            },
            Command::SetSection {
                measure: bar(2),
                label: Some(SectionLabel::new("Bridge").unwrap()),
            },
            Command::SetRepeatSection {
                replace: None,
                section: Some(RepeatSection {
                    start: bar(7),
                    kind: RepeatSectionKind::Counted {
                        end: bar(8),
                        times: RepeatCount::TWICE,
                    },
                }),
            },
            Command::PlaceEvent {
                voice: slot(GUITAR_STAFF),
                measure: MeasureRef::Existing(bar(1)),
                offset: LocalOffset::new(rational(2, 1)).unwrap(),
                value: quarter(),
                notes: vec![],
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            },
            Command::SetLetRing {
                note,
                enabled: true,
            },
            Command::SetPalmMute {
                note,
                enabled: true,
            },
            Command::SetArticulation {
                note,
                articulation: FrettedArticulation::Accent,
                enabled: true,
            },
            Command::SetVibrato {
                note,
                vibrato: Some(FrettedVibrato::Slight),
            },
            Command::SetBend {
                note,
                bend: Some(FrettedBend::new(&[[0, 0], [100, 4]]).unwrap()),
            },
            Command::SetTremoloBarVibrato {
                event: event(G1_EVENT),
                vibrato: Some(FrettedVibrato::Wide),
            },
            Command::SetTransition {
                from: NoteRef::Existing(note),
                to: NoteRef::Existing(other),
                kind: Some(TransitionKind::ShiftSlide),
            },
        ];
        let rows = fixture.rows();
        let reorder = Command::MovePart {
            part: part(PIANO),
            before: Some(part(GUITAR)),
        };
        let kinds: HashSet<_> = rows
            .iter()
            .map(|row| &row.command)
            .chain(std::iter::once(&reorder))
            .chain(closed.iter())
            .map(discriminant)
            .collect();
        assert_eq!(kinds.len(), 52);
        let whole = fixture.whole();
        let desk = &mut fixture.desk;
        let work = desk.work(whole);
        let before = desk.state();
        let watermark = desk.service.snapshot().identity_watermark();
        for command in closed {
            assert_eq!(
                desk.try_stage(work, [to_fret(note, 1, 1), command.clone()]),
                Err(WorkError::UnsupportedCommand { command: 1 }),
                "{command:?}"
            );
            let version = desk.service.work(work).unwrap();
            assert_eq!(version.revision(), WorkRevision::INITIAL);
            assert!(version.changes().is_empty());
            assert_eq!(version.candidate(), version.base());
        }
        assert_eq!(desk.state(), before);
        assert_eq!(desk.service.snapshot().identity_watermark(), watermark);
    }

    #[test]
    fn common_work_commands_require_their_named_read_and_write_targets() {
        let mut workshop = workshop();
        let (rows, whole) = (workshop.rows(), workshop.whole());
        let kinds: HashSet<_> = rows.iter().map(|row| discriminant(&row.command)).collect();
        assert_eq!((rows.len(), kinds.len()), (40, 40), "one row per command");

        let mut stage = |read: Vec<Target>, edit: Vec<Target>, command: &Command| {
            let desk = &mut workshop.desk;
            let grant = desk.service.grant_work(&WorkScope { read, edit }).unwrap();
            let work = desk.open(grant, Playability::Report);
            let result = desk.try_stage(work, [command.clone()]);
            if result.is_err() {
                let version = desk.service.work(work).unwrap();
                assert_eq!(version.revision(), WorkRevision::INITIAL);
                assert_eq!(version.candidate().score(), version.base().score());
            }
            (grant, result)
        };
        for row in rows {
            let (command, first) = (&row.command, Ok(WorkRevision::new(1)));
            let edits: Vec<Target> = row.names.iter().chain(&row.writes).cloned().collect();
            let (_, enough) = stage(row.reads.clone(), edits, command);
            assert_eq!(enough, first, "{command:?}");

            let unnamed = Err(WorkError::OutOfScope { command: 0 });
            for right in &row.names {
                let (_, refused) = stage(whole.clone(), without(&whole, right), command);
                assert_eq!(refused, unnamed, "{command:?} without {right:?}");
            }
            for right in &row.reads {
                let (_, refused) = stage(without(&whole, right), whole.clone(), command);
                assert_eq!(refused, unnamed, "{command:?} without {right:?}");
            }
            for right in &row.writes {
                let (within, refused) = stage(whole.clone(), without(&whole, right), command);
                let Err(WorkError::Command(reason)) = &refused else {
                    panic!("{command:?} without {right:?}: {refused:?}");
                };
                assert!(
                    matches!(**reason, CommandError::OutOfScope { grant, .. } if grant == within),
                    "{command:?} without {right:?}: {reason:?}"
                );
            }
        }
    }

    #[test]
    fn a_published_change_in_the_common_work_table_cannot_be_selected_again() {
        let row_count = workshop().rows().len();
        for index in 0..row_count {
            let mut workshop = workshop();
            let (rows, whole) = (workshop.rows(), workshop.whole());
            let command = &rows[index].command;
            let desk = &mut workshop.desk;
            let work = desk.work(whole);
            let staged = desk.stage(work, [command.clone()]);
            // Two proposals of the same change, of which one is approved.
            let first = desk.select(work, &staged).unwrap();
            let second = desk.select(work, &staged).unwrap();
            let review = desk.review(second);
            desk.publish(first).unwrap();
            for undone in [false, true] {
                if undone {
                    desk.undo();
                }
                let before = desk.state();
                assert!(
                    matches!(
                        desk.select(work, &staged),
                        Err(WorkError::BaseChanged { work: from, .. }) if from == work
                    ),
                    "{command:?}, undone {undone}"
                );
                // An approval asks the grant first, which covers no staff that
                // is gone.
                let gone = !undone
                    && matches!(
                        command,
                        Command::DeletePart { .. } | Command::DeleteStaff { .. }
                    );
                let approve = Action::Approve {
                    proposal: second,
                    review,
                };
                match desk.submit(approve) {
                    Err(CommandError::OutOfScope { .. }) if gone => {}
                    Err(CommandError::StaleProposal { proposal, .. })
                        if !gone && proposal == second => {}
                    other => panic!("{command:?}, undone {undone}: {other:?}"),
                }
                assert_eq!(desk.state(), before);
            }
        }
    }
}

/// Random versions, manual edits and selections against an independent rule:
/// a selection is the current project plus exactly what each chosen change
/// did to its version.
mod sums {
    use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

    use librecompose_project_core::{
        Clef, CopyScope, Dynamic, FrettedTransition, GraceKind, MeasureFormPlacement, MeasureKind,
        SectionLabel, SongMetadata, Tie, TransitionKind,
    };

    use super::*;

    /// A small deterministic generator.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from((self.0 >> 33) % u64::try_from(sides).unwrap()).unwrap()
        }

        fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
            (!items.is_empty()).then(|| items[self.roll(items.len())].clone())
        }
    }

    /// Observable score, arrangement and clip facts exercised by these batches.
    fn facts(project: &Project) -> BTreeMap<String, String> {
        let mut facts = BTreeMap::new();
        let mut add = |name: String, value: String| {
            assert!(facts.insert(name, value).is_none(), "one value per name");
        };
        let credits = project.song_metadata();
        for (field, value) in [
            ("title", credits.title()),
            ("artist", credits.artist()),
            ("author", credits.author()),
        ] {
            add(field.into(), value.into());
        }
        let timeline = project.timeline();
        let grid: Vec<MeasureId> = timeline.measures().iter().map(Measure::id).collect();
        add("grid".into(), format!("{grid:?}"));
        let form: Vec<MeasureId> = timeline.form().collect();
        add("form".into(), format!("{form:?}"));
        for measure in timeline.measures() {
            if let Some(label) = timeline.section_label(measure.id()) {
                add(format!("section {:?}", measure.id()), label.as_str().into());
            }
            add(
                format!("measure {:?}", measure.id()),
                format!("{measure:?}"),
            );
        }
        for marker in timeline.repeat_markers() {
            add(
                format!("repeat {:?}", marker.measure()),
                format!("{marker:?}"),
            );
        }
        for tempo in timeline.written_tempos() {
            add(
                format!("written tempo {:?}", tempo.position()),
                format!("{:?}", tempo.mark()),
            );
        }
        for change in timeline.tempo().changes() {
            add(
                format!("tempo {:?}", change.at()),
                format!("{:?}", change.mark()),
            );
        }
        for track in project.media().tracks() {
            for clip in track.clips() {
                add(
                    format!("clip {:?}", clip.id()),
                    format!("{:?} {clip:?}", track.id()),
                );
            }
        }
        let score = project.score().unwrap();
        let parts: Vec<PartId> = score.parts().iter().map(Part::id).collect();
        add("parts".into(), format!("{parts:?}"));
        for tie in score.ties() {
            add(format!("tie {tie:?}"), String::new());
        }
        for relation in score.transitions() {
            add(
                format!("transition {:?} {:?}", relation.from(), relation.to()),
                format!("{:?}", relation.kind()),
            );
        }
        for part in score.parts() {
            let staves: Vec<StaffId> = part.staves().iter().map(Staff::id).collect();
            add(format!("staves {:?}", part.id()), format!("{staves:?}"));
            add(
                format!("instrument {:?}", part.id()),
                format!("{:?}", part.instrument()),
            );
            for staff in part.staves() {
                let id = staff.id();
                let voices: Vec<VoiceNumber> = staff.voices().iter().map(Voice::number).collect();
                add(format!("voices {id:?}"), format!("{voices:?}"));
                for clef in staff.clefs() {
                    add(
                        format!("clef {id:?} {:?}", clef.position()),
                        format!("{clef:?}"),
                    );
                }
                for key in staff.key_changes() {
                    add(
                        format!("key {id:?} {:?}", key.measure()),
                        format!("{key:?}"),
                    );
                }
                for mark in staff.dynamics() {
                    add(
                        format!(
                            "dynamic {id:?} {:?} {:?}",
                            mark.position(),
                            mark.voice_scope()
                        ),
                        format!("{mark:?}"),
                    );
                }
                for voice in staff.voices() {
                    let voice_id = VoiceSlot::new(id, voice.number());
                    for event in voice.events() {
                        add(
                            format!("event {:?}", event.id()),
                            format!("{voice_id:?} {event:?}"),
                        );
                    }
                    for grace in voice.grace_events() {
                        add(
                            format!("grace {:?}", grace.id()),
                            format!("{voice_id:?} {grace:?}"),
                        );
                    }
                }
            }
        }
        facts
    }

    /// What a change did: every fact that differs, with its new value.
    type Delta = Vec<(String, Option<String>)>;

    fn delta(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Delta {
        let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        names
            .into_iter()
            .filter(|&name| before.get(name) != after.get(name))
            .map(|name| (name.clone(), after.get(name).cloned()))
            .collect()
    }

    /// One random command for the music of `project`. `inserted` lists the
    /// commands of the same batch that inserted a note.
    fn command(dice: &mut Dice, project: &Project, inserted: &[usize]) -> Option<Command> {
        let score = project.score().unwrap();
        let slots: Vec<(usize, VoiceSlot)> = score
            .parts()
            .iter()
            .enumerate()
            .flat_map(|(part, entry)| entry.staves().iter().map(move |staff| (part, staff)))
            .flat_map(|(part, staff)| {
                let voices = staff.voices().iter();
                voices.map(move |voice| (part, VoiceSlot::new(staff.id(), voice.number())))
            })
            .collect();
        let grid: Vec<MeasureId> = project
            .timeline()
            .measures()
            .iter()
            .map(Measure::id)
            .collect();
        let events: Vec<&Event> = slots
            .iter()
            .flat_map(|&(_, slot)| score.voice(slot).unwrap().events())
            .collect();
        let notes: Vec<Note> = events
            .iter()
            .flat_map(|event| event.notes().iter().cloned())
            .collect();
        let (part_index, voice) = dice.pick(&slots)?;
        let measure = dice.pick(&grid[..grid.len().min(4)])?;
        let beat = i64::try_from(dice.roll(4)).unwrap();
        let position = MeasurePosition::new(measure, LocalOffset::new(rational(beat, 1)).unwrap());
        let value = dice.pick(&[quarter(), quarter(), half(), whole()])?;
        let steps = [Step::C, Step::D, Step::E];
        // The guitar and the bass take a fret, wherever a deletion has left
        // them in the score. Other parts are pitched, also the ones that a
        // command added.
        let fretted = score.parts()[part_index].instrument().fretted().is_some();
        let input = |dice: &mut Dice| {
            if fretted {
                NoteInput::Fret {
                    fingering: fingering(
                        u8::try_from(1 + dice.roll(3)).unwrap(),
                        u8::try_from(dice.roll(3)).unwrap(),
                    ),
                    key: g_major(),
                }
            } else {
                NoteInput::Pitched {
                    written: natural(steps[dice.roll(3)], 4),
                }
            }
        };
        let target = |dice: &mut Dice, event: EventId| match dice.pick(inserted) {
            Some(index) if dice.roll(2) == 0 => EventRef::Inserted(index),
            _ => EventRef::Existing(event),
        };
        let staff = voice.staff();
        let at_beat = quarters(i64::try_from(4 * dice.roll(3)).unwrap());
        Some(match dice.roll(44) {
            0..=9 => Command::InsertNote {
                voice,
                position,
                value,
                input: input(dice),
            },
            10 => Command::InsertRest {
                voice,
                position,
                value,
            },
            11..=13 => {
                let event = dice.pick(&events)?.id();
                Command::AddChordTone {
                    event: target(dice, event),
                    input: input(dice),
                }
            }
            14..=17 => {
                let event = dice.pick(&events)?.id();
                Command::ChangeDuration {
                    event: target(dice, event),
                    value,
                }
            }
            18..=19 => {
                let event = dice.pick(&events)?.id();
                Command::DeleteEvent {
                    event: target(dice, event),
                }
            }
            20..=22 => {
                let note = dice.pick(&notes)?;
                match note.fingering() {
                    Some(stop) => to_fret(
                        note.id(),
                        stop.string().get(),
                        u8::try_from(dice.roll(5)).unwrap(),
                    ),
                    None => to_pitch(note.id(), natural(steps[dice.roll(3)], 4)),
                }
            }
            23 => Command::DeleteNote {
                note: dice.pick(&notes)?.id(),
            },
            24..=26 => {
                // Notes of neighboring events in one voice, often of one pitch.
                let (_, slot) = dice.pick(&slots)?;
                let events = score.voice(slot).unwrap().events();
                let index = dice.roll(events.len().max(2) - 1);
                let first = events.get(index)?.notes().first()?;
                let second = events.get(index + 1)?.notes().first()?;
                Command::AddTie {
                    from: NoteRef::Existing(first.id()),
                    to: NoteRef::Existing(second.id()),
                }
            }
            27 => {
                let tie: Tie = dice.pick(score.ties())?;
                Command::RemoveTie {
                    from: tie.from(),
                    to: tie.to(),
                }
            }
            28 => Command::InsertGraceNote {
                voice,
                position,
                sequence: u16::try_from(dice.roll(2)).unwrap(),
                kind: GraceKind::Acciaccatura,
                value: quarter(),
                input: input(dice),
            },
            29 => {
                let graces: Vec<_> = slots
                    .iter()
                    .flat_map(|&(_, slot)| score.voice(slot).unwrap().grace_events())
                    .map(|grace| grace.id())
                    .collect();
                Command::DeleteGraceEvent {
                    grace: dice.pick(&graces)?,
                }
            }
            30 => Command::SetClef {
                staff,
                position,
                clef: dice.pick(&[Clef::Treble, Clef::Bass])?,
            },
            31 => Command::SetWrittenKey {
                staff,
                measure,
                key: KeySignature::new(i8::try_from(dice.roll(3)).unwrap()).unwrap(),
            },
            32 => Command::SetDynamic {
                staff,
                position,
                voice: None,
                dynamic: dice.pick(&[Dynamic::P, Dynamic::F])?,
            },
            33 => Command::SetTempo {
                at: at_beat,
                mark: TempoMark::quarter(rational(
                    i64::try_from(90 + 10 * dice.roll(3)).unwrap(),
                    1,
                ))
                .unwrap(),
            },
            34 => Command::RemoveTempo { at: at_beat },
            35 => {
                let clips: Vec<Clip> = project.media().tracks()[0].clips().to_vec();
                let clip = dice.pick(&clips)?;
                let range = clip.range();
                Command::SplitClip {
                    clip: clip.id(),
                    at: SourceFrame::new(range.start().get() + range.frames() / 2),
                }
            }
            36 | 41..=43 => copy(dice, project)?,
            37 => drop_d(),
            38 => Command::AddVoice {
                staff,
                voice: VoiceNumber::new(2).unwrap(),
            },
            39 => match dice.roll(3) {
                0 => Command::ChangeForm {
                    order: grid.iter().copied().chain([measure]).collect(),
                },
                1 => Command::InsertMeasure {
                    before: Some(measure),
                    length: OrdinaryLength::new(rational(4, 1)).unwrap(),
                    time_signature: None,
                    kind: MeasureKind::Regular,
                    form: MeasureFormPlacement::GridOnly,
                },
                _ => Command::AddPart {
                    instrument: InstrumentAssignment::piano(),
                    staves: 1,
                    voices_per_staff: 1,
                },
            },
            _ => deletion(dice, project)?,
        })
    }

    /// Deletes a part of `project` or one of its staves, with the voices.
    fn deletion(dice: &mut Dice, project: &Project) -> Option<Command> {
        let parts: Vec<&Part> = project.score().unwrap().parts().iter().collect();
        let part = dice.pick(&parts)?;
        Some(match dice.roll(2) {
            0 => Command::DeletePart { part: part.id() },
            _ => {
                let staves: Vec<StaffId> = part.staves().iter().map(Staff::id).collect();
                Command::DeleteStaff {
                    staff: dice.pick(&staves)?,
                }
            }
        })
    }

    /// Copies one of the first four bars of `project` onto another: for all
    /// parts, or for one or two parts that it names, sometimes one of them
    /// twice.
    fn copy(dice: &mut Dice, project: &Project) -> Option<Command> {
        let grid = project.timeline().measures();
        let bars: Vec<MeasureId> = grid.iter().take(4).map(Measure::id).collect();
        let score = project.score().unwrap();
        let parts: Vec<PartId> = score.parts().iter().map(Part::id).collect();
        let scope = match dice.roll(4) {
            0 => CopyScope::AllParts,
            _ => {
                let mut named = vec![dice.pick(&parts)?];
                if dice.roll(2) == 0 {
                    named.push(dice.pick(&parts)?);
                }
                CopyScope::Parts(named)
            }
        };
        Some(Command::CopyMeasures {
            source: vec![dice.pick(&bars)?],
            target_start: dice.pick(&bars)?,
            scope,
        })
    }

    /// A random batch for `project`. Its commands often fail together.
    fn batch(dice: &mut Dice, project: &Project) -> Vec<Command> {
        // A quarter of the batches moves a note beside a tie, and another
        // quarter moves the tie itself.
        let near = beside_ties(project);
        match dice.roll(4) {
            0 => {
                if let Some(commands) = tied_move(dice, project, &near) {
                    return commands;
                }
            }
            1 => {
                if let Some((id, held)) = dice.pick(&near) {
                    let fret = u8::try_from(dice.roll(5)).unwrap();
                    return vec![to_fret(id, held.string().get(), fret)];
                }
            }
            _ => {}
        }
        let mut commands = Vec::new();
        let mut inserted = Vec::new();
        for _ in 0..=dice.roll(3) {
            if let Some(command) = command(dice, project, &inserted) {
                if matches!(command, Command::InsertNote { .. }) {
                    inserted.push(commands.len());
                }
                commands.push(command);
            }
        }
        commands
    }

    /// The fretted notes that share a voice and a measure with an end of a
    /// tie and are not tied themselves, with their stops.
    fn beside_ties(project: &Project) -> Vec<(NoteId, Fingering)> {
        let score = project.score().unwrap();
        let tied: HashSet<NoteId> = score
            .ties()
            .iter()
            .flat_map(|tie| [tie.from(), tie.to()])
            .collect();
        let voices = score
            .parts()
            .iter()
            .flat_map(|part| part.staves())
            .flat_map(|staff| staff.voices());
        let mut near = Vec::new();
        for voice in voices {
            let is_tied =
                |event: &&Event| event.notes().iter().any(|note| tied.contains(&note.id()));
            let measures: HashSet<MeasureId> = voice
                .events()
                .iter()
                .filter(is_tied)
                .map(|event| event.position().measure())
                .collect();
            let beside = voice
                .events()
                .iter()
                .filter(|event| measures.contains(&event.position().measure()));
            for note in beside.flat_map(|event| event.notes()) {
                if let Some(held) = note.fingering().filter(|_| !tied.contains(&note.id())) {
                    near.push((note.id(), held));
                }
            }
        }
        near
    }

    /// Moves both ends of a tie of `project` to another stop, with other
    /// commands between them. Neither end can move alone, so all of them make
    /// one change. A command between them often sets a note beside the tie to
    /// what it is.
    fn tied_move(
        dice: &mut Dice,
        project: &Project,
        near: &[(NoteId, Fingering)],
    ) -> Option<Vec<Command>> {
        let score = project.score().unwrap();
        let voices = score.parts().iter().flat_map(|part| part.staves());
        let events = voices
            .flat_map(|staff| staff.voices())
            .flat_map(Voice::events);
        let stops: HashMap<NoteId, Fingering> = events
            .flat_map(Event::notes)
            .filter_map(|note| Some((note.id(), note.fingering()?)))
            .collect();
        let tie: Tie = dice.pick(score.ties())?;
        let (from, to) = (stops.get(&tie.from())?, stops.get(&tie.to())?);
        if from.string() != to.string() {
            return None;
        }
        let fret = u8::try_from(dice.roll(5)).unwrap();
        let string = from.string().get();
        let mut commands = vec![to_fret(tie.from(), string, fret)];
        for _ in 0..dice.roll(3) {
            match dice.pick(near) {
                Some((id, held)) if dice.roll(3) > 0 => {
                    commands.push(to_fret(id, held.string().get(), held.fret().get()));
                }
                _ => commands.extend(command(dice, project, &[])),
            }
        }
        commands.push(to_fret(tie.to(), string, fret));
        Some(commands)
    }

    fn structure(part: &Part) -> Vec<(StaffId, Vec<VoiceNumber>)> {
        part.staves()
            .iter()
            .map(|staff| {
                (
                    staff.id(),
                    staff.voices().iter().map(Voice::number).collect(),
                )
            })
            .collect()
    }

    /// Compare the named public values across accepted transactions. An
    /// equal value at the end of several transactions need not be fresh.
    fn dependency_value(project: &Project, dependency: Dependency) -> String {
        let timeline = project.timeline();
        let score = project.score().unwrap();
        let in_cell = |id, voice, measure| {
            project
                .describe_note(id)
                .is_some_and(|note| note.voice == voice && note.position.measure() == measure)
        };
        match dependency {
            Dependency::Cell { voice, measure } => {
                let music = score.voice(voice).map(|voice| {
                    let events = voice
                        .events()
                        .iter()
                        .filter(|event| event.position().measure() == measure)
                        .collect::<Vec<_>>();
                    let grace = voice
                        .grace_events()
                        .iter()
                        .filter(|event| event.position().measure() == measure)
                        .collect::<Vec<_>>();
                    (events, grace)
                });
                let links: Vec<_> = score
                    .transitions()
                    .iter()
                    .filter(|link| {
                        in_cell(link.from(), voice, measure) || in_cell(link.to(), voice, measure)
                    })
                    .collect();
                // A tie assignment also invalidates the two notes' cells.
                let ties: Vec<_> = score
                    .ties()
                    .iter()
                    .filter(|tie| {
                        in_cell(tie.from(), voice, measure) || in_cell(tie.to(), voice, measure)
                    })
                    .collect();
                format!("{music:?} {links:?} {ties:?}")
            }
            Dependency::Tie {
                voice,
                from_measure,
                to_measure,
            } => {
                let ties: Vec<_> = score
                    .ties()
                    .iter()
                    .filter(|tie| {
                        in_cell(tie.from(), voice, from_measure)
                            && in_cell(tie.to(), voice, to_measure)
                    })
                    .collect();
                format!("{ties:?}")
            }
            Dependency::StaffMarkings(id) => {
                let markings = score
                    .parts()
                    .iter()
                    .flat_map(Part::staves)
                    .find(|staff| staff.id() == id)
                    .map(|staff| (staff.clefs(), staff.key_changes(), staff.dynamics()));
                format!("{markings:?}")
            }
            Dependency::Instrument(id) => {
                // A part structure change also advances its instrument fact.
                let instrument = score
                    .part(id)
                    .map(|part| (part.instrument(), structure(part)));
                format!("{instrument:?}")
            }
            Dependency::Grid => format!(
                "{:?} {:?} {:?}",
                timeline.measures(),
                timeline.repeat_markers(),
                timeline.written_tempos()
            ),
            Dependency::Form => format!(
                "{:?}",
                timeline
                    .occurrences()
                    .map(|(occurrence, start)| {
                        let bar = timeline
                            .measures()
                            .iter()
                            .find(|measure| measure.id() == occurrence.measure())
                            .unwrap();
                        (occurrence, start, bar.actual_length())
                    })
                    .collect::<Vec<_>>()
            ),
            Dependency::Tempo => format!("{:?}", timeline.tempo()),
            Dependency::Track(id) => format!("{:?}", project.media().track(id)),
            Dependency::PartStructure(id) => format!("{:?}", score.part(id).map(structure)),
            Dependency::ScoreStructure => format!(
                "{:?}",
                score
                    .parts()
                    .iter()
                    .map(|part| (part.id(), structure(part)))
                    .collect::<Vec<_>>()
            ),
            Dependency::SongMetadata => {
                let song = project.song_metadata();
                format!("{:?}", (song.title(), song.artist(), song.author()))
            }
            Dependency::SectionLabels => format!(
                "{:?}",
                timeline
                    .measures()
                    .iter()
                    .filter_map(|bar| {
                        timeline
                            .section_label(bar.id())
                            .map(|label| (bar.id(), label.as_str()))
                    })
                    .collect::<Vec<_>>()
            ),
            Dependency::Document => format!("{:?}", project.revision()),
        }
    }

    #[test]
    fn a_selection_shows_disjoint_transitions_labels_and_credits_before_approval() {
        let mut desk = Desk::passage();
        let added = desk.edit([
            fretted(GUITAR_STAFF, at(1, 1, 1), 1, 2),
            fretted(GUITAR_STAFF, at(4, 0, 1), 2, 1),
        ]);
        let Outcome::Edited { results, .. } = added.outcome else {
            panic!("expected two new notes");
        };
        let [second, ringing] = [0, 1].map(|index| inserted(&results[index]).1);
        let work = desk.work(everything());
        let chosen = desk.stage(work, [bass_c2()]);
        desk.edit([
            Command::SetTransition {
                from: NoteRef::Existing(note(G1)),
                to: NoteRef::Existing(second),
                kind: Some(TransitionKind::ShiftSlide),
            },
            Command::SetSection {
                measure: bar(2),
                label: Some(SectionLabel::new("Bridge").unwrap()),
            },
            Command::SetSection {
                measure: bar(6),
                label: Some(SectionLabel::new("Coda").unwrap()),
            },
            Command::SetSongMetadata {
                metadata: SongMetadata::new("One", "Two", "Three").unwrap(),
            },
            Command::SetLetRing {
                note: ringing,
                enabled: true,
            },
        ]);
        let check_written_context = |project: &Project| {
            assert_eq!(
                project.score().unwrap().transitions(),
                [FrettedTransition::new(
                    note(G1),
                    second,
                    TransitionKind::ShiftSlide
                )]
            );
            let timeline = project.timeline();
            let labels: Vec<_> = timeline
                .measures()
                .iter()
                .filter_map(|measure| {
                    let id = measure.id();
                    timeline.section_label(id).map(|label| (id, label.as_str()))
                })
                .collect();
            assert_eq!(labels, [(bar(2), "Bridge"), (bar(6), "Coda")]);
            let credit = project.song_metadata();
            assert_eq!(
                (credit.title(), credit.artist(), credit.author()),
                ("One", "Two", "Three"),
                "the selected score must show the musician's credits"
            );
            assert!(project.describe_note(ringing).unwrap().let_ring());
        };

        let expected = facts(desk.service.snapshot());
        let main_and_history = desk.state();
        let bass = inserted(&desk.change(work, chosen[0]).results()[0]).1;
        let proposal = desk.select(work, &chosen).unwrap();
        let candidate = desk
            .service
            .proposal(proposal)
            .unwrap()
            .candidate()
            .unwrap();
        check_written_context(candidate);
        assert_eq!(candidate.describe_note(bass).unwrap().midi(), Some(36));
        assert_eq!(desk.state(), main_and_history);
        assert!(desk.service.snapshot().describe_note(bass).is_none());

        desk.publish(proposal).unwrap();
        let published = desk.service.snapshot();
        check_written_context(published);
        assert_eq!(published.describe_note(bass).unwrap().midi(), Some(36));
        let actual = facts(published);
        assert!(
            expected
                .iter()
                .all(|(key, value)| actual.get(key) == Some(value))
        );
    }

    #[test]
    fn a_selected_slide_refret_reads_the_other_bar_even_after_undo() {
        let mut desk = Desk::passage();
        let added = desk.edit([
            fretted(GUITAR_STAFF, at(1, 3, 1), 1, 2),
            fretted(GUITAR_STAFF, at(2, 0, 1), 1, 4),
            fretted(GUITAR_STAFF, at(4, 0, 1), 2, 1),
        ]);
        let Outcome::Edited { results, .. } = added.outcome else {
            panic!("expected two connected notes and a separate note");
        };
        let [source, partner, unrelated] = [0, 1, 2].map(|index| inserted(&results[index]).1);
        desk.edit([Command::SetTransition {
            from: NoteRef::Existing(source),
            to: NoteRef::Existing(partner),
            kind: Some(TransitionKind::ShiftSlide),
        }]);

        let work = desk.work(everything());
        let chosen = desk.stage(work, [to_fret(source, 1, 1)]);
        let source_cell = cell(GUITAR_STAFF, 1);
        let partner_cell = cell(GUITAR_STAFF, 2);
        let effect = desk.change(work, chosen[0]).effect();
        assert_eq!(effect.writes, [source_cell]);
        assert!(
            effect.reads.contains(&partner_cell),
            "the proposal reads the next bar's slide endpoint"
        );

        // A later fret edit in the same voice, clear of the slide, may rebase.
        desk.edit([to_fret(unrelated, 2, 3)]);
        let before_partner_edit = desk.service.snapshot().clone();
        let proposal = desk.select(work, &chosen).unwrap();
        let candidate = desk
            .service
            .proposal(proposal)
            .unwrap()
            .candidate()
            .unwrap();
        assert_eq!(shown(candidate, source).2, Some(fingering(1, 1)));
        assert_eq!(shown(candidate, partner).2, Some(fingering(1, 4)));
        assert_eq!(shown(candidate, unrelated).2, Some(fingering(2, 3)));
        assert_eq!(
            candidate.score().unwrap().transitions(),
            [FrettedTransition::new(
                source,
                partner,
                TransitionKind::ShiftSlide
            )]
        );

        desk.edit([to_fret(partner, 1, 5)]);
        let changed = Err(WorkError::BaseChanged {
            work,
            changed: vec![partner_cell],
        });
        assert_eq!(desk.select(work, &chosen), changed);
        assert_eq!(desk.service.changed(proposal), Ok(vec![partner_cell]));
        desk.undo();
        assert_eq!(desk.service.snapshot(), &before_partner_edit);
        assert_eq!(desk.select(work, &chosen), changed);
        assert_eq!(desk.service.changed(proposal), Ok(vec![partner_cell]));
    }

    #[test]
    fn a_selection_adds_exactly_its_changes_to_the_current_project() {
        // Counts that keep the test from passing on empty cases.
        let (mut changes, mut selected, mut partial, mut stale, mut rebased) = (0, 0, 0, 0, 0);
        let (mut published, mut late, mut joined) = (0, 0, 0);
        // Versions that copy measures after a part or a staff has gone, and
        // the selections that hold such a copy.
        let (mut reached, mut reaching) = (0, 0);
        for seed in 0..160 {
            let mut dice = Dice(seed);
            let mut desk = Desk::passage();
            // A bass note and two tied ones after it, for changes of several
            // commands.
            desk.edit([bass_c2()]);
            tie_the_bass(&mut desk);
            // The project starts with some random music.
            for _ in 0..10 {
                let commands = batch(&mut dice, desk.service.snapshot());
                desk.submit(Action::Edit {
                    commands,
                    playability: Playability::Report,
                })
                .ok();
            }
            let mut targets = everything();
            // Voices and measures that an edit added are in scope as well.
            for part in desk.service.snapshot().score().unwrap().parts() {
                let timeline = desk.service.snapshot().timeline();
                targets.push(Target::Measures {
                    part: part.id(),
                    measures: timeline.measures().iter().map(Measure::id).collect(),
                });
                targets.push(Target::Instrument(part.id()));
                for staff in part.staves() {
                    targets.push(Target::StaffMarkings(staff.id()));
                }
            }
            let work = desk.work(targets);
            // Every fourth version first loses a part or a staff, and copies
            // measures after its other stages.
            let directed = seed % 4 == 0;
            let version = |desk: &Desk| desk.service.work(work).unwrap().candidate().clone();
            if directed {
                let gone = deletion(&mut dice, &version(&desk));
                desk.try_stage(work, gone).ok();
            }
            for _ in 0..8 {
                let commands = batch(&mut dice, &version(&desk));
                desk.try_stage(work, commands).ok();
            }
            if directed {
                let copied = copy(&mut dice, &version(&desk));
                desk.try_stage(work, copied).ok();
            }

            // What each change did, from the versions the prefixes lead to.
            let staged = desk.changes(work);
            changes += staged.len();
            let commands = |&id: &ChangeId| desk.change(work, id).commands().len();
            joined += staged.iter().filter(|id| commands(id) > 2).count();
            let holds = |index: usize, wanted: fn(&Command) -> bool| {
                let mut commands = desk.change(work, staged[index]).commands().iter();
                commands.any(wanted)
            };
            let first_deletion = (0..staged.len()).find(|&index| {
                holds(index, |command| {
                    matches!(
                        command,
                        Command::DeletePart { .. } | Command::DeleteStaff { .. }
                    )
                })
            });
            let later_copies: Vec<usize> = first_deletion
                .into_iter()
                .flat_map(|first| first + 1..staged.len())
                .filter(|&index| {
                    holds(index, |command| {
                        matches!(command, Command::CopyMeasures { .. })
                    })
                })
                .collect();
            reached += usize::from(!later_copies.is_empty());
            let mut states = vec![facts(desk.service.snapshot())];
            for end in 1..=staged.len() {
                let proposal = desk.select(work, &staged[..end]).unwrap();
                let candidate = desk.service.proposal(proposal).unwrap().candidate();
                states.push(facts(candidate.unwrap()));
            }
            assert_eq!(
                states.last().unwrap(),
                &facts(desk.service.work(work).unwrap().candidate()),
                "seed {seed}"
            );
            let deltas: Vec<Delta> = states
                .windows(2)
                .map(|pair| delta(&pair[0], &pair[1]))
                .collect();

            let mut observed = vec![desk.service.snapshot().clone()];
            for round in 0..8 {
                // The second half meets a project that went on.
                if round >= 4 {
                    let commands = batch(&mut dice, desk.service.snapshot());
                    desk.submit(Action::Edit {
                        commands,
                        playability: Playability::Report,
                    })
                    .ok();
                    observed.push(desk.service.snapshot().clone());
                }
                let mut chosen = BTreeSet::new();
                let mut open: Vec<usize> =
                    (0..staged.len()).filter(|_| dice.roll(4) == 0).collect();
                while let Some(index) = open.pop() {
                    if chosen.insert(index) {
                        let requires = desk.change(work, staged[index]).requires();
                        open.extend(
                            requires
                                .iter()
                                .map(|id| staged.iter().position(|other| other == id).unwrap()),
                        );
                    }
                }
                let ids: Vec<ChangeId> = chosen.iter().map(|&index| staged[index]).collect();
                if ids.is_empty() {
                    continue;
                }
                let proposal = match desk.select(work, &ids) {
                    Ok(proposal) => proposal,
                    Err(WorkError::BaseChanged {
                        work: rejected,
                        changed,
                    }) if round >= 4 => {
                        assert_eq!(rejected, work);
                        assert!(!changed.is_empty());
                        for fact in changed {
                            assert!(
                                ids.iter().any(|id| desk
                                    .change(work, *id)
                                    .effect()
                                    .reads
                                    .contains(&fact)),
                                "seed {seed}, round {round}: the selection never read {fact:?}"
                            );
                            assert!(
                                observed.windows(2).any(|pair| {
                                    dependency_value(&pair[0], fact)
                                        != dependency_value(&pair[1], fact)
                                }),
                                "seed {seed}, round {round}: no published write to {fact:?}"
                            );
                        }
                        stale += 1;
                        continue;
                    }
                    Err(error) => panic!("seed {seed}, changes {chosen:?}: {error:?}"),
                };
                selected += 1;
                partial += usize::from(ids.len() < staged.len());
                reaching += usize::from(later_copies.iter().any(|copy| chosen.contains(copy)));
                rebased += usize::from(
                    desk.service.revision() > desk.service.work(work).unwrap().base().revision(),
                );
                let with_chosen = |project: &Project| {
                    let mut expected = facts(project);
                    for (name, value) in chosen.iter().flat_map(|&index| &deltas[index]) {
                        match value {
                            Some(value) => expected.insert(name.clone(), value.clone()),
                            None => expected.remove(name),
                        };
                    }
                    expected
                };
                let expected = with_chosen(desk.service.snapshot());
                let candidate = desk.service.proposal(proposal).unwrap().candidate();
                let result = facts(candidate.unwrap());
                assert_eq!(
                    delta(&expected, &result),
                    [],
                    "seed {seed}, changes {chosen:?}: {:?}",
                    chosen
                        .iter()
                        .map(|&index| desk.change(work, staged[index]).commands())
                        .collect::<Vec<_>>()
                );
                if round < 6 {
                    continue;
                }
                // The last rounds publish it, after one more edit by hand.
                let commands = batch(&mut dice, desk.service.snapshot());
                desk.submit(Action::Edit {
                    commands,
                    playability: Playability::Report,
                })
                .ok();
                observed.push(desk.service.snapshot().clone());
                let review = match desk.service.review(proposal, Evidence::ScoreOnly) {
                    Ok(review) => review,
                    Err(CommandError::StaleProposal { .. }) => {
                        late += 1;
                        continue;
                    }
                    Err(error) => panic!("seed {seed}, changes {chosen:?}: {error:?}"),
                };
                let expected = with_chosen(desk.service.snapshot());
                desk.submit(Action::Approve { proposal, review }).unwrap();
                let result = facts(desk.service.snapshot());
                assert_eq!(delta(&expected, &result), [], "seed {seed}, {chosen:?}");
                published += 1;
                observed.push(desk.service.snapshot().clone());
            }
        }
        println!(
            "{changes} changes, {selected} selections, {partial} partial, {rebased} rebased, \
             {stale} stale, {published} published, {late} late, {joined} of three or more \
             commands, {reached} versions with a copy after a deletion, in {reaching} selections"
        );
        assert!(changes > 1_000 && partial > 400 && rebased > 50 && stale > 50);
        assert!(published > 20 && late > 5 && joined > 20);
        assert!(reached > 25 && reaching > 50);
    }
}

/// What the holder of a grant learns about music outside it.
mod disclosure {
    use librecompose_project_core::{
        CopyScope, GraceEvent, GraceKind, MeasureFormPlacement, PercussionKit, PercussionSound,
        PercussionSoundId, Tie,
    };

    use super::*;

    fn bars(id: u128, numbers: &[u128]) -> Target {
        Target::Measures {
            part: part(id),
            measures: numbers.iter().map(|&number| bar(number)).collect(),
        }
    }

    /// A version under a grant with these separate rights.
    fn work(desk: &mut Desk, read: Vec<Target>, edit: Vec<Target>) -> WorkVersionId {
        let grant = desk.service.grant_work(&WorkScope { read, edit }).unwrap();
        desk.open(grant, Playability::Report)
    }

    #[test]
    fn a_view_shows_the_read_targets_of_the_granted_snapshot_and_nothing_else() {
        let mut desk = Desk::passage();
        let id = work(&mut desk, vec![bars(PIANO, &[2])], vec![bars(BASS, &[3])]);
        desk.stage(id, [bass_c2()]);
        // A later manual edit does not reach the view.
        desk.edit([to_pitch(note(PIANO_C4), natural(Step::D, 4))]);
        let delegate = desk.delegate(id);
        let view = delegate.view(None).unwrap();
        assert_eq!(delegate.view(Some(id)), Ok(view.clone()));
        let music: Vec<_> = view
            .music
            .iter()
            .map(|entry| (entry.part, entry.voice, entry.measure, entry.events.len()))
            .collect();
        assert_eq!(
            music,
            [
                (part(PIANO), slot(PIANO_UPPER), bar(2), 1),
                (part(PIANO), slot(PIANO_LOWER), bar(2), 1),
            ]
        );
        let notes: Vec<_> = view
            .notes
            .iter()
            .map(|entry| (entry.note, entry.midi().unwrap()))
            .collect();
        assert_eq!(
            notes,
            [
                (note(PIANO_C4), 60),
                (note(PIANO_E4), 64),
                (note(PIANO_C3), 48)
            ]
        );
        assert!(view.instruments.is_empty() && view.markings.is_empty());
        assert!(view.tracks.is_empty() && view.ties.is_empty());
        assert_eq!(
            (view.parts, view.grid, view.form, view.tempo),
            (None, None, None, None)
        );
    }

    #[test]
    fn a_view_of_everything_holds_the_whole_project() {
        let mut desk = Desk::passage();
        let id = work(&mut desk, everything(), vec![]);
        let view = desk.delegate(id).view(None).unwrap();
        let project = desk.service.snapshot();
        // Four voices in eight bars.
        assert_eq!(view.music.len(), 32);
        assert_eq!(view.notes, project.describe_notes().collect::<Vec<_>>());
        assert_eq!(view.instruments.len(), 3);
        assert_eq!(view.markings.len(), 4);
        assert_eq!(view.parts.unwrap()[1].staves.len(), 2);
        assert_eq!(view.grid.unwrap().measures, project.timeline().measures());
        assert_eq!(view.form.unwrap(), (1..=8).map(bar).collect::<Vec<_>>());
        assert_eq!(view.tempo.as_ref(), Some(project.timeline().tempo()));
        assert_eq!(view.tracks, project.media().tracks());
    }

    #[test]
    fn staff_and_grid_targets_show_the_exact_granted_markings() {
        use librecompose_project_core::{
            BarlineEnd, BarlineStart, Clef, ClefChange, Dynamic, DynamicMark, KeyChange,
            RepeatCount, RepeatMarker, StaffView, WrittenTempo,
        };

        let mut desk = Desk::passage();
        let guitar = slot(GUITAR_STAFF);
        let piano = slot(PIANO_UPPER);
        let positions = [at(2, 1, 1), at(4, 0, 1)];
        let clefs = [Clef::Treble, Clef::Bass];
        let keys = [g_major(), KeySignature::new(-2).unwrap()];
        let dynamics = [Dynamic::P, Dynamic::F];
        for (i, voice) in [guitar, piano].into_iter().enumerate() {
            desk.edit([
                Command::SetClef {
                    staff: voice.staff(),
                    position: positions[i],
                    clef: clefs[i],
                },
                Command::SetWrittenKey {
                    staff: voice.staff(),
                    measure: positions[i].measure(),
                    key: keys[i],
                },
                Command::SetDynamic {
                    staff: voice.staff(),
                    position: positions[i],
                    voice: None,
                    dynamic: dynamics[i],
                },
            ]);
        }
        let mark = TempoMark::quarter(rational(97, 1)).unwrap();
        let repeat = RepeatMarker::new(
            bar(4),
            BarlineStart::Normal,
            BarlineEnd::RepeatEnd {
                times: RepeatCount::TWICE,
            },
            None,
        );
        desk.edit([
            Command::SetWrittenTempo {
                position: at(4, 2, 1),
                mark,
            },
            Command::SetRepeatMarkers {
                marker: repeat.clone(),
            },
        ]);
        let expected = [guitar, piano]
            .into_iter()
            .enumerate()
            .map(|(i, voice)| StaffView {
                staff: voice.staff(),
                clefs: vec![ClefChange::new(positions[i], clefs[i])],
                key_changes: vec![KeyChange::new(positions[i].measure(), keys[i])],
                dynamics: vec![DynamicMark::staff(positions[i], dynamics[i])],
            })
            .collect::<Vec<_>>();
        let broad = work(&mut desk, everything(), vec![]);
        let staff = work(
            &mut desk,
            vec![Target::StaffMarkings(piano.staff())],
            vec![],
        );
        let grid = work(&mut desk, vec![Target::Grid], vec![]);
        desk.edit([Command::SetDynamic {
            staff: piano.staff(),
            position: positions[1],
            voice: None,
            dynamic: Dynamic::Mf,
        }]);

        let whole = desk.delegate(broad).view(Some(broad)).unwrap();
        assert_eq!(&whole.markings[..2], expected);
        assert!(whole.markings[2..].iter().all(|staff| {
            staff.clefs.is_empty() && staff.key_changes.is_empty() && staff.dynamics.is_empty()
        }));
        let whole_grid = whole.grid.unwrap();
        assert_eq!(whole_grid.repeat_markers, [repeat]);
        assert_eq!(
            whole_grid.written_tempos,
            [WrittenTempo::new(at(4, 2, 1), mark)]
        );
        let staff = desk.delegate(staff).view(None).unwrap();
        assert_eq!(staff.markings, expected[1..]);
        assert_eq!(staff.grid, None);
        let grid = desk.delegate(grid).view(None).unwrap();
        assert!(grid.markings.is_empty());
        assert_eq!(grid.grid, Some(whole_grid));
    }

    #[test]
    fn a_view_shows_a_voice_bar_by_bar_with_its_grace_notes() {
        let grace = |position, fret| Command::InsertGraceNote {
            voice: slot(GUITAR_STAFF),
            position,
            sequence: 0,
            kind: GraceKind::Acciaccatura,
            value: quarter(),
            input: NoteInput::Fret {
                fingering: fingering(1, fret),
                key: g_major(),
            },
        };
        let mut desk = Desk::passage();
        // The open string of bar 1 gets company there and in bars 2 and 4.
        desk.edit([
            fretted(GUITAR_STAFF, at(1, 1, 1), 1, 1),
            fretted(GUITAR_STAFF, at(2, 0, 1), 1, 3),
            fretted(GUITAR_STAFF, at(4, 2, 1), 1, 7),
            fretted(GUITAR_STAFF, at(4, 3, 1), 1, 8),
            grace(at(1, 1, 1), 2),
            grace(at(2, 0, 1), 5),
            grace(at(4, 2, 1), 5),
        ]);
        let id = work(&mut desk, vec![bars(GUITAR, &[1, 3, 4])], vec![]);
        let view = desk.delegate(id).view(None).unwrap();
        let music: Vec<_> = view
            .music
            .iter()
            .map(|entry| {
                let events: Vec<_> = entry.events.iter().map(Event::position).collect();
                let graces = entry.grace_events.iter().map(GraceEvent::position);
                (entry.measure, events, graces.collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(
            music,
            [
                (bar(1), vec![at(1, 0, 1), at(1, 1, 1)], vec![at(1, 1, 1)]),
                (bar(3), vec![], vec![]),
                (bar(4), vec![at(4, 2, 1), at(4, 3, 1)], vec![at(4, 2, 1)]),
            ]
        );
        // E4 and F4, then B4 and C5. The G4 of bar 2 is left out.
        let sounding: Vec<_> = view
            .notes
            .iter()
            .map(|entry| entry.midi().unwrap())
            .collect();
        assert_eq!(sounding, [64, 65, 71, 72]);
    }

    #[test]
    fn reading_and_changing_are_separate_rights() {
        let mut desk = Desk::passage();
        // Reads the guitar, changes the bass.
        let id = work(&mut desk, vec![bars(GUITAR, &[1])], vec![bars(BASS, &[3])]);
        assert_eq!(
            desk.try_stage(id, [to_fret(note(G1), 1, 2)]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        assert_eq!(desk.stage(id, [bass_c2()]).len(), 1);
        let view = desk.delegate(id).view(Some(id)).unwrap();
        assert!(view.music.iter().all(|entry| entry.part == part(GUITAR)));

        // No read target at all shows nothing.
        let id = work(&mut desk, vec![], vec![bars(BASS, &[3])]);
        let view = desk.delegate(id).view(None).unwrap();
        assert!(view.music.is_empty() && view.notes.is_empty());
        assert_eq!(desk.stage(id, [bass_c2()]).len(), 1);
    }

    #[test]
    fn a_hidden_note_answers_like_a_missing_one() {
        let mut desk = Desk::passage();
        let scope = vec![bars(GUITAR, &[1])];
        let id = work(&mut desk, scope.clone(), scope);
        let refused = Err(WorkError::OutOfScope { command: 0 });
        // A piano note that exists, and one that does not.
        for probed in [note(PIANO_C4), note(0x5FFF)] {
            assert_eq!(desk.try_stage(id, [to_fret(probed, 1, 1)]), refused);
        }
        // An occupied and a free beat of the piano.
        for beat in [0, 3] {
            assert_eq!(
                desk.try_stage(
                    id,
                    [Command::InsertRest {
                        voice: slot(PIANO_UPPER),
                        position: at(2, beat, 1),
                        value: quarter(),
                    }]
                ),
                refused
            );
        }
        // A refused batch issues no identity: the next one is the first after
        // the passage.
        let staged = desk.stage(id, [fretted(GUITAR_STAFF, at(1, 1, 1), 1, 3)]);
        assert_eq!(
            inserted(&desk.change(id, staged[0]).results()[0]),
            (event(0x8A04), note(0x8A05))
        );
    }

    #[test]
    fn a_copy_takes_only_music_that_the_grant_shows() {
        let copy = Command::CopyMeasures {
            source: vec![bar(2)],
            target_start: bar(7),
            scope: CopyScope::Parts(vec![part(PIANO)]),
        };
        let mut desk = Desk::passage();
        // Bar 7 is in both rights, bar 2 is not readable: copying it would
        // show it.
        let id = work(
            &mut desk,
            vec![bars(PIANO, &[7])],
            vec![bars(PIANO, &[2, 7])],
        );
        assert_eq!(
            desk.try_stage(id, [copy.clone()]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        let id = work(
            &mut desk,
            vec![bars(PIANO, &[2, 7])],
            vec![bars(PIANO, &[7])],
        );
        assert_eq!(desk.stage(id, [copy.clone()]).len(), 1);
        // The target has to be in scope as well.
        let id = work(
            &mut desk,
            vec![bars(PIANO, &[2, 7])],
            vec![bars(PIANO, &[2])],
        );
        assert_eq!(
            desk.try_stage(id, [copy]),
            Err(WorkError::OutOfScope { command: 0 })
        );
    }

    #[test]
    fn the_reason_of_a_failure_is_told_only_about_readable_music() {
        let mut desk = Desk::passage();
        // Beat 1 of bar 1 is taken by `g1`.
        let taken = || [fretted(GUITAR_STAFF, at(1, 0, 1), 2, 1)];
        let guitar = || vec![bars(GUITAR, &[1])];
        let open = work(&mut desk, guitar(), guitar());
        assert_eq!(
            desk.try_stage(open, taken()),
            Err(WorkError::from(CommandError::Rejected {
                command: 0,
                reason: Rejection::Overlap {
                    voice: slot(GUITAR_STAFF),
                    other: event(G1_EVENT),
                },
            }))
        );
        let closed = work(&mut desk, vec![], guitar());
        assert_eq!(desk.try_stage(closed, taken()), Err(WorkError::Withheld));
        // The trusted caller gets the full reason of a failed selection, the
        // delegate only what it may read.
        let grant = desk
            .service
            .grant_work(&WorkScope {
                read: vec![],
                edit: guitar(),
            })
            .unwrap();
        let id = desk.open(grant, Playability::Report);
        let staged = desk.stage(id, [to_fret(note(G1), 1, 2)]);
        desk.service
            .narrow_grant(grant, &WorkScope::default())
            .unwrap();
        let revision = WorkRevision::new(1);
        assert_eq!(
            desk.service.select(id, revision, &staged),
            Err(WorkError::from(CommandError::OutOfScope {
                grant,
                dependency: cell(GUITAR_STAFF, 1),
            }))
        );
        assert_eq!(
            desk.delegate(id).select(id, revision, &staged),
            Err(WorkError::Withheld)
        );
    }

    #[test]
    fn a_broken_tie_is_named_only_when_both_of_its_ends_are_readable() {
        let mut desk = Desk::passage();
        let (first, from, to) = tie_the_bass(&mut desk);
        let edit = || vec![bars(BASS, &[3])];
        let narrow = work(&mut desk, edit(), edit());
        let wide = work(&mut desk, vec![bars(BASS, &[3, 4])], edit());
        let eighth = WrittenValue::new(NoteValue::Eighth, 0).unwrap();
        for (command, reason) in [
            (
                to_fret(from, 3, 5),
                StructureError::TiePitchMismatch { from, to },
            ),
            // The shorter note no longer reaches the bar line.
            (
                Command::ChangeDuration {
                    event: EventRef::Existing(first),
                    value: eighth,
                },
                StructureError::InvalidTieAdjacency { from, to },
            ),
        ] {
            assert_eq!(
                desk.try_stage(narrow, [command.clone()]),
                Err(WorkError::Withheld)
            );
            assert_eq!(
                desk.try_stage(wide, [command]),
                Err(WorkError::from(CommandError::Invalid(reason)))
            );
        }
    }

    #[test]
    fn a_tie_into_a_hidden_measure_is_neither_shown_nor_named() {
        let mut desk = Desk::passage();
        let (first, from, to) = tie_the_bass(&mut desk);
        let edit = || vec![bars(BASS, &[3])];
        let narrow = work(&mut desk, edit(), edit());
        let wide = work(&mut desk, vec![bars(BASS, &[3, 4])], edit());
        let mut ties = |id| desk.delegate(id).view(None).unwrap().ties;
        assert_eq!(ties(narrow), []);
        assert_eq!(ties(wide), [Tie::new(from, to)]);

        // Deleting the first note would take the tie from the second, which
        // the grant does not cover.
        let delete = Command::DeleteEvent {
            event: EventRef::Existing(first),
        };
        assert_eq!(
            desk.try_stage(narrow, [delete.clone()]),
            Err(WorkError::Withheld)
        );
        let grant = desk.service.work(wide).unwrap().grant();
        assert_eq!(
            desk.try_stage(wide, [delete]),
            Err(WorkError::from(CommandError::OutOfScope {
                grant,
                dependency: Dependency::Tie {
                    voice: slot(BASS_STAFF),
                    from_measure: bar(3),
                    to_measure: bar(4),
                },
            }))
        );
        for id in [narrow, wide] {
            let version = desk.service.work(id).unwrap();
            assert_eq!(version.revision(), WorkRevision::INITIAL);
            assert_eq!(version.candidate().score(), version.base().score());
        }
    }

    #[test]
    fn a_new_form_does_not_name_a_clip_of_a_hidden_track() {
        let track = TrackId::new(TRACK).unwrap();
        let occurrence = Occurrence::new(bar(2), 1).unwrap();
        let mut desk = Desk::passage();
        let by_hand = desk.edit([Command::AddClip {
            track,
            source: SourceId::new(TAKE).unwrap(),
            range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(4_800)).unwrap(),
            anchor: Anchor::Beat(quarters(4)),
            link: Some(occurrence),
        }]);
        let Outcome::Edited { results, .. } = &by_hand.outcome else {
            panic!("expected an edit");
        };
        let CommandResult::ClipAdded { clip, .. } = results[0] else {
            panic!("expected a clip, got {results:?}");
        };
        // The clip belongs to bar 2, which would no longer play.
        let skipping = Command::ChangeForm {
            order: [1, 3, 4, 5, 6, 7, 8].map(bar).to_vec(),
        };
        let id = work(&mut desk, vec![Target::Form], everything());
        assert_eq!(
            desk.try_stage(id, [skipping.clone()]),
            Err(WorkError::Withheld)
        );
        let id = work(
            &mut desk,
            vec![Target::Form, Target::Track(track)],
            everything(),
        );
        assert_eq!(
            desk.try_stage(id, [skipping]),
            Err(WorkError::from(CommandError::Rejected {
                command: 0,
                reason: Rejection::LinkedOccurrence { clip, occurrence },
            }))
        );
    }

    #[test]
    fn a_limit_of_the_whole_project_does_not_name_a_hidden_part() {
        let mut desk = Desk::passage();
        let guitar = || vec![bars(GUITAR, &[1])];
        let doubled = || [1, 2].map(|fret| tone(EventRef::Existing(event(G1_EVENT)), 1, fret));
        // Three notes on one string of the guitar make three conflicts.
        let id = work(&mut desk, guitar(), guitar());
        let staged = desk.stage(id, doubled());
        // 91 notes on one string of the bass make 4,095, one below the limit.
        let crowd = (1..91).map(|_| tone(EventRef::Inserted(0), 1, 0));
        desk.edit(
            [fretted(BASS_STAFF, at(5, 0, 1), 1, 0)]
                .into_iter()
                .chain(crowd),
        );

        // The count passes the limit in the bass, which the holder may not
        // read.
        let revision = WorkRevision::new(1);
        let over = StructureError::TooManyStringConflicts {
            part: part(BASS),
            limit: 4_096,
        };
        let over = WorkError::from(CommandError::Invalid(over));
        assert_eq!(
            desk.service.select(id, revision, &staged),
            Err(over.clone())
        );
        assert_eq!(
            desk.delegate(id).select(id, revision, &staged),
            Err(WorkError::Withheld)
        );
        let later = work(&mut desk, guitar(), guitar());
        assert_eq!(desk.try_stage(later, doubled()), Err(WorkError::Withheld));
    }

    #[test]
    fn a_new_order_of_measures_does_not_name_a_hidden_tie() {
        let mut desk = Desk::passage();
        let (_, from, to) = tie_the_bass(&mut desk);
        // Bar 4 no longer follows bar 3.
        let apart = Command::ChangeForm {
            order: [1, 2, 3, 5, 4, 6, 7, 8].map(bar).to_vec(),
        };
        let id = work(&mut desk, vec![Target::Form], everything());
        assert_eq!(
            desk.try_stage(id, [apart.clone()]),
            Err(WorkError::Withheld)
        );
        let id = work(&mut desk, everything(), everything());
        let reason = StructureError::InvalidTieAdjacency { from, to };
        assert_eq!(
            desk.try_stage(id, [apart]),
            Err(WorkError::from(CommandError::Invalid(reason)))
        );
    }

    #[test]
    fn a_new_length_needs_the_whole_measure_to_be_readable() {
        let shorter = Command::SetMeasureLength {
            measure: bar(2),
            length: OrdinaryLength::new(rational(3, 1)).unwrap(),
            time_signature: None,
            kind: MeasureKind::Regular,
        };
        let mut desk = Desk::passage();
        // A whole note of the piano fills bar 2. Its end is no business of a
        // holder who may not read the piano, whether by the reason or by the
        // command that finds it.
        let id = work(&mut desk, vec![Target::Grid], everything());
        assert_eq!(
            desk.try_stage(id, [shorter.clone()]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        let mut markings = everything();
        markings.retain(|target| !matches!(target, Target::StaffMarkings(_)));
        let id = work(&mut desk, markings, everything());
        assert_eq!(
            desk.try_stage(id, [shorter.clone()]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        let id = work(&mut desk, everything(), everything());
        assert!(matches!(
            desk.try_stage(id, [shorter]),
            Err(WorkError::Command(reason))
                if matches!(*reason, CommandError::Rejected {
                    command: 0,
                    reason: Rejection::MeasureOverflow { .. },
                })
        ));
    }

    #[test]
    fn a_retuning_does_not_name_a_hidden_written_key() {
        let mut desk = Desk::passage();
        let staff = StaffId::new(GUITAR_STAFF).unwrap();
        let six_flats = KeySignature::new(-6).unwrap();
        desk.edit([Command::SetWrittenKey {
            staff,
            measure: bar(1),
            key: six_flats,
        }]);
        // A guitar that is written a major second above its sound would have
        // to sound in eight flats.
        let assignment = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let guitar = assignment.fretted().unwrap();
        let transposed = Command::RetunePart {
            part: part(GUITAR),
            instrument: FrettedInstrument::new(
                guitar.tuning().clone(),
                guitar.highest_fret(),
                Capo::NONE,
                Transposition::B_FLAT,
            )
            .unwrap(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: g_major(),
            },
        };
        let mut hidden = everything();
        hidden.retain(|target| *target != Target::StaffMarkings(staff));
        let id = work(&mut desk, hidden, everything());
        assert_eq!(
            desk.try_stage(id, [transposed.clone()]),
            Err(WorkError::Withheld)
        );
        let id = work(&mut desk, everything(), everything());
        let reason = StructureError::UnrepresentableConcertKey {
            part: part(GUITAR),
            staff,
            measure: bar(1),
            written: six_flats,
        };
        assert_eq!(
            desk.try_stage(id, [transposed]),
            Err(WorkError::from(CommandError::Invalid(reason)))
        );
    }

    #[test]
    fn a_retuning_needs_the_whole_part_to_be_readable() {
        let mut desk = Desk::passage();
        let id = work(
            &mut desk,
            vec![Target::Instrument(part(GUITAR))],
            everything(),
        );
        assert_eq!(
            desk.try_stage(id, [drop_d()]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        // Whether the other bars are empty is not told either.
        let id = work(&mut desk, vec![bars(GUITAR, &[1])], everything());
        assert_eq!(
            desk.try_stage(id, [drop_d()]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        let whole = vec![bars(GUITAR, &[1, 2, 3, 4, 5, 6, 7, 8])];
        let id = work(&mut desk, whole, everything());
        assert_eq!(desk.stage(id, [drop_d()]).len(), 1);
    }

    #[test]
    fn a_linked_clip_needs_the_form_and_the_grid_to_be_readable() {
        // A clip that is linked to a pass shows where the pass starts, which
        // tells of the order and the lengths of the bars before it.
        let track = TrackId::new(TRACK).unwrap();
        let add = |link| Command::AddClip {
            track,
            source: SourceId::new(TAKE).unwrap(),
            range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(4_800)).unwrap(),
            anchor: Anchor::Beat(quarters(4)),
            link,
        };
        let clips = || vec![Target::Track(track)];
        let played = Occurrence::new(bar(2), 1).unwrap();
        let never_played = Occurrence::new(bar(2), 2).unwrap();
        let refused = Err(WorkError::OutOfScope { command: 0 });
        let mut desk = Desk::passage();

        // A holder of the track alone adds clips, and none that is linked.
        let id = work(&mut desk, clips(), clips());
        for link in [played, never_played] {
            assert_eq!(desk.try_stage(id, [add(Some(link))]), refused);
        }
        assert_eq!(desk.stage(id, [add(None)]).len(), 1);
        // Neither the form nor the grid alone is enough.
        for seen in [Target::Form, Target::Grid] {
            let mut read = clips();
            read.push(seen);
            let id = work(&mut desk, read, clips());
            assert_eq!(desk.try_stage(id, [add(Some(played))]), refused);
        }
        let mut read = clips();
        read.extend([Target::Form, Target::Grid]);
        let id = work(&mut desk, read, clips());
        assert_eq!(desk.stage(id, [add(Some(played))]).len(), 1);
    }

    #[test]
    fn a_clip_uses_only_a_take_that_a_readable_track_plays() {
        let track = TrackId::new(TRACK).unwrap();
        let add = Command::AddClip {
            track,
            source: SourceId::new(TAKE).unwrap(),
            range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
            anchor: Anchor::Beat(quarters(0)),
            link: None,
        };
        let mut desk = Desk::passage();
        let id = work(&mut desk, vec![], vec![Target::Track(track)]);
        assert_eq!(
            desk.try_stage(id, [add.clone()]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        let id = work(
            &mut desk,
            vec![Target::Track(track)],
            vec![Target::Track(track)],
        );
        assert_eq!(desk.stage(id, [add]).len(), 1);
    }

    #[test]
    fn a_version_belongs_to_the_delegate_of_its_grant() {
        let mut desk = Desk::passage();
        let mine = desk.work(melody_and_bass());
        let staged = desk.stage(mine, [bass_c2()]);
        let other = desk.grant(everything());
        let missing = WorkError::UnknownWork(mine);
        let mut delegate = desk.service.work_delegate(other);
        let revision = WorkRevision::new(1);
        assert_eq!(delegate.view(Some(mine)), Err(missing.clone()));
        assert_eq!(
            delegate.stage(mine, revision, &[bass_c2()]),
            Err(missing.clone())
        );
        assert_eq!(
            delegate.select(mine, revision, &staged),
            Err(missing.clone())
        );
        assert_eq!(delegate.discard(mine), Err(missing.clone()));

        // Its holder discards the version and is told so from then on. To
        // the other grant it still looks like a missing one.
        let owner = desk.service.work(mine).unwrap().grant();
        let mut delegate = desk.service.work_delegate(owner);
        delegate.discard(mine).unwrap();
        let discarded = WorkError::WorkDiscarded(mine);
        assert_eq!(delegate.view(Some(mine)), Err(discarded.clone()));
        assert_eq!(
            delegate.select(mine, revision, &staged),
            Err(discarded.clone())
        );
        assert_eq!(delegate.discard(mine), Err(discarded));
        let mut delegate = desk.service.work_delegate(other);
        assert_eq!(delegate.view(Some(mine)), Err(missing.clone()));
        assert_eq!(
            delegate.stage(mine, revision, &[bass_c2()]),
            Err(missing.clone())
        );
        assert_eq!(
            delegate.select(mine, revision, &staged),
            Err(missing.clone())
        );
        assert_eq!(delegate.discard(mine), Err(missing));
    }

    #[test]
    fn the_two_kinds_of_grant_do_not_stand_in_for_each_other() {
        let mut desk = Desk::passage();
        // A delegate reads whole snapshots, so no work grant opens one.
        let work = desk.grant(melody_and_bass());
        let request = desk.request(Action::Propose {
            commands: vec![to_fret(note(G1), 1, 2)],
            playability: Playability::Report,
        });
        let mut delegate = desk.service.delegate(work);
        assert_eq!(delegate.snapshot(), Err(CommandError::Denied));
        assert_eq!(delegate.revision(), Err(CommandError::Denied));
        assert_eq!(delegate.submit(request), Err(CommandError::Denied));

        let proposals = desk.service.grant(melody_and_bass()).unwrap();
        let denied = WorkError::from(CommandError::Denied);
        let mut delegate = desk.service.work_delegate(proposals);
        assert_eq!(delegate.view(None), Err(denied.clone()));
        assert_eq!(delegate.open(Playability::Report), Err(denied));
        assert_eq!(
            desk.service.narrow_grant(proposals, &WorkScope::default()),
            Err(CommandError::Denied)
        );
    }

    #[test]
    fn stale_work_is_explained_to_its_holder_only_by_facts_that_the_grant_shows() {
        let mut desk = Desk::passage();
        let bar = || vec![bars(GUITAR, &[1])];
        let tuning = Dependency::Instrument(part(GUITAR));
        let mut with_tuning = bar();
        with_tuning.push(Target::Instrument(part(GUITAR)));
        let narrow = work(&mut desk, bar(), bar());
        let wide = work(&mut desk, with_tuning, bar());
        let edit = || [to_fret(note(G1), 1, 2)];
        let from_narrow = desk.stage(narrow, edit());
        let from_wide = desk.stage(wide, edit());
        let revision = WorkRevision::new(1);
        let stale = |work, changed: &[Dependency]| {
            Err(WorkError::BaseChanged {
                work,
                changed: changed.to_vec(),
            })
        };

        // By hand, another note in the bar, which both may read.
        desk.edit([fretted(GUITAR_STAFF, at(1, 1, 1), 1, 3)]);
        let bar = cell(GUITAR_STAFF, 1);
        for (work, staged) in [(narrow, &from_narrow), (wide, &from_wide)] {
            assert_eq!(
                desk.service.select(work, revision, staged),
                stale(work, &[bar])
            );
            assert_eq!(
                desk.delegate(work).select(work, revision, staged),
                stale(work, &[bar])
            );
        }

        // Then the guitar gets another tuning. The musician learns of both.
        // The holder is told why its work is out of date only with the right
        // to read the instrument as well.
        desk.edit([drop_d()]);
        assert_eq!(
            desk.service.select(narrow, revision, &from_narrow),
            stale(narrow, &[bar, tuning])
        );
        assert_eq!(
            desk.delegate(narrow).select(narrow, revision, &from_narrow),
            Err(WorkError::Withheld)
        );
        assert_eq!(
            desk.delegate(wide).select(wide, revision, &from_wide),
            stale(wide, &[bar, tuning])
        );
    }

    #[test]
    fn a_full_voice_is_named_only_to_a_holder_that_reads_all_of_it() {
        let ornament = |measure, sequence| Command::InsertGraceNote {
            voice: slot(GUITAR_STAFF),
            position: at(measure, 0, 1),
            sequence,
            kind: GraceKind::Acciaccatura,
            value: quarter(),
            input: NoteInput::Fret {
                fingering: fingering(2, 1),
                key: g_major(),
            },
        };
        let bar = || vec![bars(GUITAR, &[1])];
        let every_bar = || vec![bars(GUITAR, &[1, 2, 3, 4, 5, 6, 7, 8])];
        let full = Rejection::TooManyGraceEvents(slot(GUITAR_STAFF));

        // By hand, bar 8 gets as many grace notes as one voice can hold.
        let mut desk = Desk::passage();
        desk.edit((0..16_384).map(|sequence| ornament(8, sequence)));
        // One more does not fit into bar 1. The count is of the whole voice.
        let narrow = work(&mut desk, bar(), bar());
        assert_eq!(
            desk.try_stage(narrow, [ornament(1, 0)]),
            Err(WorkError::Withheld)
        );
        let wide = work(&mut desk, every_bar(), bar());
        assert_eq!(
            desk.try_stage(wide, [ornament(1, 0)]),
            Err(WorkError::from(CommandError::Rejected {
                command: 0,
                reason: full.clone(),
            }))
        );

        // The voice fills up after the change was staged. Why the change no
        // longer fits is decided by music that it never read.
        let mut desk = Desk::passage();
        let id = work(&mut desk, every_bar(), every_bar());
        let staged = desk.stage(id, [ornament(1, 0)]);
        desk.edit((0..16_384).map(|sequence| ornament(8, sequence)));
        let revision = WorkRevision::new(1);
        assert_eq!(
            desk.service.select(id, revision, &staged),
            Err(WorkError::NotRepeatable {
                change: staged[0],
                reason: Some(full),
            })
        );
        assert_eq!(
            desk.delegate(id).select(id, revision, &staged),
            Err(WorkError::Withheld)
        );
    }

    #[test]
    fn a_refused_selection_is_explained_only_when_the_grant_shows_all_of_it() {
        let mut desk = Desk::passage();
        let grant = desk.grant(melody_and_bass());
        let id = desk.open(grant, Playability::Report);
        let staged = desk.stage(id, [to_fret(note(G1), 1, 2), bass_c2()]);
        // The holder keeps the right to read the guitar and may change nothing.
        let narrower = WorkScope {
            read: vec![bars(GUITAR, &[1])],
            edit: Vec::new(),
        };
        desk.service.narrow_grant(grant, &narrower).unwrap();
        let revision = WorkRevision::new(1);
        let outside = WorkError::from(CommandError::OutOfScope {
            grant,
            dependency: cell(GUITAR_STAFF, 1),
        });

        // The guitar change alone names the bar that the holder reads.
        assert_eq!(
            desk.delegate(id).select(id, revision, &staged[..1]),
            Err(outside.clone())
        );
        // With the bass, the selection names music the holder no longer reads.
        assert_eq!(desk.service.select(id, revision, &staged), Err(outside));
        assert_eq!(
            desk.delegate(id).select(id, revision, &staged),
            Err(WorkError::Withheld)
        );
    }

    #[test]
    fn the_debug_form_of_a_delegate_shows_only_its_grant() {
        let mut desk = Desk::passage();
        let grant = desk.service.grant_work(&WorkScope::default()).unwrap();
        assert_eq!(
            format!("{:?}", desk.service.work_delegate(grant)),
            format!("WorkDelegate {{ grant: {grant:?}, .. }}")
        );
    }

    #[test]
    fn deleting_does_not_tell_whether_there_is_hidden_music() {
        let refused = Err(WorkError::OutOfScope { command: 0 });
        let mut desk = Desk::passage();
        // Bar 1 holds a guitar note and bar 2 piano notes. Bar 6 is empty.
        let scope = vec![Target::Grid, Target::Form];
        let id = work(&mut desk, scope.clone(), scope);
        for number in [1, 2, 6] {
            let delete = Command::DeleteMeasure {
                measure: bar(number),
            };
            assert_eq!(desk.try_stage(id, [delete]), refused, "bar {number}");
        }
        // The piano holds notes, and the bass none. The lower staff of the
        // piano holds one, and the upper staff of an empty part none.
        let scope = vec![Target::ScoreStructure];
        let id = work(&mut desk, scope.clone(), scope);
        for id_of_part in [PIANO, BASS] {
            let delete = Command::DeletePart {
                part: part(id_of_part),
            };
            assert_eq!(desk.try_stage(id, [delete]), refused);
        }
        for staff in [PIANO_LOWER, BASS_STAFF] {
            let delete = Command::DeleteStaff {
                staff: StaffId::new(staff).unwrap(),
            };
            assert_eq!(desk.try_stage(id, [delete]), refused);
        }
    }

    #[test]
    fn deleting_what_does_not_exist_answers_like_deleting_what_is_hidden() {
        let staff = |id| StaffId::new(id).unwrap();
        let refused = Err(WorkError::OutOfScope { command: 0 });
        let mut desk = Desk::passage();
        // The structure alone. The second of each pair does not exist.
        let scope = vec![Target::ScoreStructure];
        let id = work(&mut desk, scope.clone(), scope);
        for number in [PIANO, 0xFFFF] {
            let delete = Command::DeletePart { part: part(number) };
            assert_eq!(desk.try_stage(id, [delete]), refused, "{number:#x}");
        }
        for number in [PIANO_LOWER, 0xFFFF] {
            let delete = Command::DeleteStaff {
                staff: staff(number),
            };
            assert_eq!(desk.try_stage(id, [delete]), refused, "{number:#x}");
        }
        // The grid, the form and every marking, and none of the music.
        let mut scope = vec![Target::Grid, Target::Form];
        for number in [GUITAR_STAFF, PIANO_UPPER, PIANO_LOWER, BASS_STAFF] {
            scope.push(Target::StaffMarkings(staff(number)));
        }
        let id = work(&mut desk, scope.clone(), scope);
        for number in [6, 0x99] {
            let measure = bar(number);
            let delete = Command::DeleteMeasure { measure };
            assert_eq!(desk.try_stage(id, [delete]), refused, "bar {number:#x}");
            let shorten = Command::SetMeasureLength {
                measure,
                length: OrdinaryLength::new(rational(3, 1)).unwrap(),
                time_signature: None,
                kind: MeasureKind::Regular,
            };
            assert_eq!(desk.try_stage(id, [shorten]), refused, "bar {number:#x}");
        }
    }

    #[test]
    fn a_version_deletes_what_it_added_and_what_was_there_before() {
        // What a version adds hides nothing, so it stands in no deletion's
        // way, although no target can name it.
        let measure = Command::InsertMeasure {
            before: None,
            length: OrdinaryLength::new(rational(4, 1)).unwrap(),
            time_signature: None,
            kind: MeasureKind::Regular,
            form: MeasureFormPlacement::GridOnly,
        };
        let staff = Command::AddStaff {
            part: part(PIANO),
            voices: 1,
        };
        let new_part = Command::AddPart {
            instrument: InstrumentAssignment::piano(),
            staves: 1,
            voices_per_staff: 1,
        };
        let lower = StaffId::new(PIANO_LOWER).unwrap();
        // After each addition: the added thing itself, where one command
        // deletes it, and what was there before.
        type Added = fn(&CommandResult) -> Option<Command>;
        let cases: [(Command, Added); 3] = [
            (measure, |made| match *made {
                CommandResult::MeasureInserted { measure } => {
                    Some(Command::DeleteMeasure { measure })
                }
                _ => None,
            }),
            (staff, |made| match *made {
                CommandResult::StaffAdded { staff, .. } => Some(Command::DeleteStaff { staff }),
                _ => None,
            }),
            // A new part cannot go again: no target names its instrument.
            (new_part, |_| None),
        ];
        for (addition, its_deletion) in cases {
            let before = [
                Command::DeleteMeasure { measure: bar(8) },
                Command::DeletePart { part: part(BASS) },
                Command::DeleteStaff { staff: lower },
                Command::DeletePart { part: part(PIANO) },
            ];
            let mut desk = Desk::passage();
            let id = desk.work(everything());
            let added = desk.stage(id, [addition.clone()]);
            let own = its_deletion(&desk.change(id, added[0]).results()[0]);
            for delete in before.into_iter().chain(own) {
                let mut desk = Desk::passage();
                let id = desk.work(everything());
                desk.stage(id, [addition.clone()]);
                assert_eq!(
                    desk.try_stage(id, [delete.clone()]),
                    Ok(WorkRevision::new(2)),
                    "{delete:?} after {addition:?}"
                );
            }
        }
    }

    #[test]
    fn a_new_form_opens_no_bar_that_the_granted_snapshot_never_plays() {
        // The form leaves out bar 2, which holds the notes of the piano. The
        // holder may read the first pass of every bar and change the form.
        let order = [1, 3, 4, 5, 6, 7, 8];
        let mut desk = Desk::start(passage(Some(&order)));
        let first_passes = Target::Occurrences {
            part: part(PIANO),
            occurrences: (1..=8)
                .map(|number| Occurrence::new(bar(number), 1).unwrap())
                .collect(),
        };
        let id = work(&mut desk, vec![first_passes], vec![Target::Form]);
        assert!(desk.delegate(id).view(None).unwrap().notes.is_empty());
        // In its own version every bar plays once. Bar 2 stays hidden.
        let all = (1..=8).map(bar).collect();
        assert_eq!(
            desk.stage(id, [Command::ChangeForm { order: all }]).len(),
            1
        );
        let view = desk.delegate(id).view(Some(id)).unwrap();
        assert!(view.notes.is_empty(), "{:?}", view.notes);
    }

    #[test]
    fn a_measure_joins_the_form_only_with_the_right_to_change_the_form() {
        let insert = |form| Command::InsertMeasure {
            before: Some(bar(2)),
            length: OrdinaryLength::new(rational(4, 1)).unwrap(),
            time_signature: None,
            kind: MeasureKind::Regular,
            form,
        };
        // Bar 2 plays twice, so a new bar before it has no single place in
        // the form. A holder of the grid alone is not told so.
        let order = [1, 2, 2, 3, 4, 5, 6, 7, 8];
        let mut desk = Desk::start(passage(Some(&order)));
        let grid = vec![Target::Grid];
        let id = work(&mut desk, grid.clone(), grid.clone());
        assert_eq!(
            desk.try_stage(id, [insert(MeasureFormPlacement::InForm)]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        assert_eq!(
            desk.stage(id, [insert(MeasureFormPlacement::GridOnly)])
                .len(),
            1
        );
        // With both rights the reason is told.
        let both = vec![Target::Grid, Target::Form];
        let id = work(&mut desk, both.clone(), both);
        let ambiguous = Rejection::AmbiguousFormPlacement(bar(2));
        assert_eq!(
            desk.try_stage(id, [insert(MeasureFormPlacement::InForm)]),
            Err(WorkError::from(CommandError::Rejected {
                command: 0,
                reason: ambiguous,
            }))
        );
        // The right to change the form without the right to read it is not
        // enough to learn why.
        let id = work(&mut desk, grid, vec![Target::Grid, Target::Form]);
        assert_eq!(
            desk.try_stage(id, [insert(MeasureFormPlacement::InForm)]),
            Err(WorkError::Withheld)
        );
    }

    #[test]
    fn a_pass_that_the_version_adds_is_not_in_the_grant() {
        // The grant lists the one pass of bar 1. In its own version the bar
        // plays twice, and the second pass is not listed.
        let first_pass = Target::Occurrences {
            part: part(GUITAR),
            occurrences: vec![Occurrence::new(bar(1), 1).unwrap()],
        };
        let mut desk = Desk::passage();
        let id = desk.work(vec![first_pass, Target::Form]);
        let twice = [1, 1, 2, 3, 4, 5, 6, 7, 8].map(bar).to_vec();
        assert_eq!(
            desk.stage(id, [Command::ChangeForm { order: twice }]).len(),
            1
        );
        assert_eq!(
            desk.try_stage(id, [to_fret(note(G1), 1, 2)]),
            Err(WorkError::OutOfScope { command: 0 })
        );
    }

    #[test]
    fn a_holder_is_told_which_of_its_changes_a_selection_lacks() {
        let mut desk = Desk::passage();
        let scope = vec![bars(GUITAR, &[1])];
        let id = work(&mut desk, scope.clone(), scope);
        let staged = desk.stage(id, [to_fret(note(G1), 1, 2), to_fret(note(G1), 1, 3)]);
        assert_eq!(
            desk.delegate(id)
                .select(id, WorkRevision::new(1), &staged[1..]),
            Err(WorkError::MissingPrerequisites {
                change: staged[1],
                missing: vec![staged[0]],
            })
        );
    }

    #[test]
    fn a_voice_full_of_events_is_named_only_to_a_holder_that_reads_all_of_it() {
        // 256 new bars of 16 quarters take 256 rests of a sixty-fourth each.
        // Together with the note of bar 1 the guitar voice is full.
        let long = OrdinaryLength::new(rational(16, 1)).unwrap();
        let short = WrittenValue::new(NoteValue::SixtyFourth, 0).unwrap();
        let mut desk = Desk::passage();
        let more = desk.edit((0..256).map(|_| Command::InsertMeasure {
            before: None,
            length: long,
            time_signature: None,
            kind: MeasureKind::Regular,
            form: MeasureFormPlacement::GridOnly,
        }));
        let Outcome::Edited { results, .. } = &more.outcome else {
            panic!("expected an edit");
        };
        let mut rests = Vec::new();
        for made in results {
            let CommandResult::MeasureInserted { measure } = *made else {
                panic!("expected a measure, got {made:?}");
            };
            rests.extend((0..256).map(|step| Command::InsertRest {
                voice: slot(GUITAR_STAFF),
                position: MeasurePosition::new(
                    measure,
                    LocalOffset::new(rational(step, 16)).unwrap(),
                ),
                value: short,
            }));
        }
        rests.truncate(Voice::MAX_EVENTS - 1);
        for chunk in rests.chunks(16_384) {
            desk.edit(chunk.to_vec());
        }
        assert_eq!(
            events(desk.service.snapshot(), GUITAR_STAFF).len(),
            Voice::MAX_EVENTS
        );

        // One more event does not fit into bar 1. The count is of the whole
        // voice, which the holder of bar 1 does not read.
        let scope = vec![bars(GUITAR, &[1])];
        let id = work(&mut desk, scope.clone(), scope);
        let rest = Command::InsertRest {
            voice: slot(GUITAR_STAFF),
            position: at(1, 3, 1),
            value: quarter(),
        };
        assert_eq!(desk.try_stage(id, [rest.clone()]), Err(WorkError::Withheld));
        // A holder that reads every bar of the guitar is told.
        let grid = desk.service.snapshot().timeline().measures().iter();
        let every_bar = vec![Target::Measures {
            part: part(GUITAR),
            measures: grid.map(Measure::id).collect(),
        }];
        let id = work(&mut desk, every_bar, vec![bars(GUITAR, &[1])]);
        assert_eq!(
            desk.try_stage(id, [rest]),
            Err(WorkError::from(CommandError::Rejected {
                command: 0,
                reason: Rejection::TooManyEvents(slot(GUITAR_STAFF)),
            }))
        );
    }

    #[test]
    fn a_copy_of_no_part_or_past_the_last_measure_tells_nothing_of_the_grid() {
        let copy = |source: Vec<MeasureId>, target, scope| Command::CopyMeasures {
            source,
            target_start: bar(target),
            scope,
        };
        let refused = Err(WorkError::OutOfScope { command: 0 });
        let mut desk = Desk::passage();
        let scope = vec![bars(GUITAR, &[1])];
        let id = work(&mut desk, scope.clone(), scope);
        // No part, and a part that does not exist: a bar of the grant, a
        // hidden bar and a missing bar all get the same answer.
        let no_part = CopyScope::Parts(Vec::new());
        let missing_part = CopyScope::Parts(vec![part(0xFFFF)]);
        let with_missing_part = CopyScope::Parts(vec![part(GUITAR), part(0xFFFF)]);
        for scope in [no_part, missing_part, with_missing_part] {
            for (source, target) in [(1, 1), (1, 5), (5, 1), (0x99, 1), (1, 0x99)] {
                let command = copy(vec![bar(source)], target, scope.clone());
                assert_eq!(
                    desk.try_stage(id, [command]),
                    refused,
                    "{source} to {target}"
                );
            }
            // Nor does the answer change where the grid ends.
            for count in [7, 8] {
                let command = copy(vec![bar(1); count], 2, scope.clone());
                assert_eq!(desk.try_stage(id, [command]), refused, "{count} bars");
            }
        }
        // A copy of nothing names nothing either, wherever it is aimed.
        for target in [1, 5, 0x99] {
            let command = copy(Vec::new(), target, CopyScope::Parts(vec![part(GUITAR)]));
            assert_eq!(desk.try_stage(id, [command]), refused, "to {target}");
        }

        // A holder of the last two bars is not told that there is no third.
        let tail = work(
            &mut desk,
            vec![bars(GUITAR, &[1])],
            vec![bars(GUITAR, &[7, 8])],
        );
        let guitar = CopyScope::Parts(vec![part(GUITAR)]);
        assert_eq!(
            desk.try_stage(tail, [copy(vec![bar(1); 3], 7, guitar.clone())]),
            refused
        );
        assert_eq!(
            desk.stage(tail, [copy(vec![bar(1); 2], 7, guitar.clone())])
                .len(),
            1
        );
        // Every bar that a copy fills has to be in scope, not only the first.
        let first = work(
            &mut desk,
            vec![bars(GUITAR, &[1])],
            vec![bars(GUITAR, &[7])],
        );
        assert_eq!(
            desk.try_stage(first, [copy(vec![bar(1); 2], 7, guitar)]),
            refused
        );
    }

    #[test]
    fn a_copy_that_names_a_hidden_part_without_a_voice_answers_as_for_a_missing_part() {
        let copy = |parts: &[PartId]| Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::Parts(parts.to_vec()),
        };
        let refused = Err(WorkError::OutOfScope { command: 0 });
        let (guitar, empty, missing) = (part(GUITAR), part(EMPTY), part(0xFFFF));
        // The fourth part has no staff, and so no bar that a target could
        // name. Whether a copy may name it must not tell that it exists.
        let mut desk = Desk::start(passage_with_an_empty_part());
        let scope = vec![bars(GUITAR, &[1, 2])];
        let id = work(&mut desk, scope.clone(), scope.clone());
        assert_eq!(desk.try_stage(id, [copy(&[guitar, missing])]), refused);
        assert_eq!(desk.try_stage(id, [copy(&[guitar, empty])]), refused);
        assert_eq!(desk.try_stage(id, [copy(&[empty])]), refused);
        assert_eq!(desk.stage(id, [copy(&[guitar])]).len(), 1);

        // A holder that reads the instrument of the part knows of it and may
        // name it. The copy fills the guitar alone.
        let mut read = scope.clone();
        read.push(Target::Instrument(empty));
        let id = work(&mut desk, read, scope);
        let staged = desk.stage(id, [copy(&[guitar, empty])]);
        assert_eq!(staged.len(), 1);
        assert_eq!(desk.change(id, staged[0]).effect().events.len(), 1);
        assert_eq!(desk.try_stage(id, [copy(&[guitar, missing])]), refused);

        // A copy of all parts names none of them, so a part without a voice
        // does not stand in its way, hidden or not.
        let id = desk.work(everything());
        let all = Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::AllParts,
        };
        assert_eq!(desk.stage(id, [all]).len(), 1);
    }

    /// What a version added hides nothing. The holder names the new bass
    /// although no target of its grant can, also after the version took the
    /// only staff of that part away.
    #[test]
    fn a_copy_may_name_a_part_that_the_version_added_and_emptied() {
        let mut desk = Desk::passage();
        let id = desk.work(everything());
        let addition = desk.stage(id, [second_bass()]);
        let (new, staff) = match desk.change(id, addition[0]).results() {
            [CommandResult::PartAdded { part, staves }] => (*part, staves[0]),
            other => panic!("expected a part, got {other:?}"),
        };
        desk.stage(id, [Command::DeleteStaff { staff }]);
        let copy = Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::Parts(vec![part(GUITAR), new]),
        };
        let staged = desk.stage(id, [copy]);
        assert_eq!(staged.len(), 1);
        assert_eq!(desk.change(id, staged[0]).effect().events.len(), 1);
    }

    /// The fourth part has a voice on its second staff alone. A holder that
    /// reads the instrument of the part and none of its bars may not copy
    /// them.
    #[test]
    fn a_copy_needs_the_bars_of_a_part_whose_first_staff_has_no_voice() {
        let project = passage(None);
        let mut parts = project.score().unwrap().parts().to_vec();
        let staves = [
            Staff::new(StaffId::new(0x3A0A).unwrap(), []).unwrap(),
            Staff::new(
                StaffId::new(0x3A0B).unwrap(),
                [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
            )
            .unwrap(),
        ];
        parts.push(Part::new(part(EMPTY), InstrumentAssignment::piano(), staves).unwrap());
        let project = Project::with_media(
            project.id(),
            project.timeline().clone(),
            Some(Score::new(parts).unwrap()),
            project.media().clone(),
        )
        .unwrap();
        let mut desk = Desk::start(project);
        let copy = |parts: &[PartId]| Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::Parts(parts.to_vec()),
        };
        let scope = vec![bars(GUITAR, &[1, 2]), Target::Instrument(part(EMPTY))];
        let id = work(&mut desk, scope.clone(), scope.clone());
        assert_eq!(
            desk.try_stage(id, [copy(&[part(GUITAR), part(EMPTY)])]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        assert_eq!(desk.stage(id, [copy(&[part(GUITAR)])]).len(), 1);
        // With the bars of the part, the same copy is within the grant.
        let mut wider = scope;
        wider.push(bars(EMPTY, &[1, 2]));
        let id = work(&mut desk, wider.clone(), wider);
        assert_eq!(
            desk.stage(id, [copy(&[part(GUITAR), part(EMPTY)])]).len(),
            1
        );
    }

    /// A copy of all parts would write the bars of every part, also of one
    /// that the grant shows nothing of. It does not pass that part over.
    #[test]
    fn a_copy_of_all_parts_does_not_pass_a_hidden_part_over() {
        let all = Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(3),
            scope: CopyScope::AllParts,
        };
        let mut desk = Desk::passage();
        let mut scope = vec![
            bars(GUITAR, &[1, 3]),
            bars(BASS, &[1, 3]),
            Target::Instrument(part(GUITAR)),
            Target::Instrument(part(BASS)),
        ];
        let id = work(&mut desk, scope.clone(), scope.clone());
        assert_eq!(
            desk.try_stage(id, [all.clone()]),
            Err(WorkError::OutOfScope { command: 0 })
        );
        // With the bars of the piano, the same copy is within the grant.
        scope.push(bars(PIANO, &[1, 3]));
        let id = work(&mut desk, scope.clone(), scope);
        assert_eq!(desk.stage(id, [all]).len(), 1);
    }

    /// A copy of all parts read which parts there are. Why it is stale is
    /// told to its holder only under a grant that shows them.
    #[test]
    fn a_stale_copy_of_all_parts_tells_of_the_parts_only_to_a_holder_that_reads_them() {
        let copy = Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::AllParts,
        };
        let mut desk = Desk::passage();
        let mut without_parts = everything();
        without_parts.retain(|target| *target != Target::ScoreStructure);
        let shown = work(&mut desk, everything(), everything());
        let hidden = work(&mut desk, without_parts, everything());
        let from_shown = desk.stage(shown, [copy.clone()]);
        let from_hidden = desk.stage(hidden, [copy]);
        // By hand, a second bass.
        desk.edit([Command::AddPart {
            instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
            staves: 1,
            voices_per_staff: 1,
        }]);
        let revision = WorkRevision::new(1);
        let stale = |work| {
            Err(WorkError::BaseChanged {
                work,
                changed: vec![Dependency::ScoreStructure],
            })
        };
        // The musician learns of it for both versions.
        for (work, staged) in [(shown, &from_shown), (hidden, &from_hidden)] {
            assert_eq!(desk.service.select(work, revision, staged), stale(work));
        }
        assert_eq!(
            desk.delegate(shown).select(shown, revision, &from_shown),
            stale(shown)
        );
        assert_eq!(
            desk.delegate(hidden).select(hidden, revision, &from_hidden),
            Err(WorkError::Withheld)
        );
    }

    #[test]
    fn a_new_form_in_the_version_opens_no_bar_for_reading() {
        // Bar 2 plays twice. The holder may read its first pass, which shows
        // nothing of a bar that both passes share, and may change the form
        // and bar 7 of the piano.
        let order = [1, 2, 2, 3, 4, 5, 6, 7, 8];
        let mut desk = Desk::start(passage(Some(&order)));
        let first_pass = Target::Occurrences {
            part: part(PIANO),
            occurrences: vec![Occurrence::new(bar(2), 1).unwrap()],
        };
        let id = work(
            &mut desk,
            vec![first_pass],
            vec![Target::Form, bars(PIANO, &[7])],
        );
        let copy = Command::CopyMeasures {
            source: vec![bar(2)],
            target_start: bar(7),
            scope: CopyScope::Parts(vec![part(PIANO)]),
        };
        let hidden = Err(WorkError::OutOfScope { command: 0 });
        assert!(desk.delegate(id).view(None).unwrap().music.is_empty());
        assert_eq!(desk.try_stage(id, [copy.clone()]), hidden);

        // In its own version the bar plays once. It stays as hidden as it was.
        let once = (1..=8).map(bar).collect();
        assert_eq!(
            desk.stage(id, [Command::ChangeForm { order: once }]).len(),
            1
        );
        let view = desk.delegate(id).view(Some(id)).unwrap();
        assert!(view.music.is_empty() && view.notes.is_empty());
        assert_eq!(desk.try_stage(id, [copy]), hidden);
    }

    #[test]
    fn one_unplayable_hit_that_the_grant_does_not_show_withholds_them_all() {
        let drums = part(0x2A09);
        let kick = PercussionSoundId::new(0x9A01).unwrap();
        let input = NoteInput::Percussion { sound: kick };
        let hit = |voice, number| Command::InsertNote {
            voice,
            position: at(number, 0, 1),
            value: quarter(),
            input,
        };
        let flam = |voice, number| Command::InsertGraceNote {
            voice,
            position: at(number, 0, 1),
            sequence: 0,
            kind: GraceKind::Acciaccatura,
            value: quarter(),
            input,
        };
        // A kit that has no staff yet. The version adds one and writes into
        // bars 1 and 3. Its holder may read bar 1 alone. Then the kick loses
        // its MIDI number, and none of the hits can play any more.
        let told = |second: Option<&dyn Fn(VoiceSlot, u128) -> Command>| {
            let project = passage(None);
            let kit = PercussionKit::new([PercussionSound::new(kick, "kick", Some(36)).unwrap()]);
            let mut parts = project.score().unwrap().parts().to_vec();
            let instrument = InstrumentAssignment::percussion(kit.unwrap());
            parts.push(Part::new(drums, instrument, []).unwrap());
            let mut desk = Desk::start(
                Project::with_media(
                    project.id(),
                    project.timeline().clone(),
                    Some(Score::new(parts).unwrap()),
                    project.media().clone(),
                )
                .unwrap(),
            );
            let bars = |numbers: &[u128]| bars(0x2A09, numbers);
            let kit = Target::Instrument(drums);
            let scope = WorkScope {
                read: vec![kit.clone(), bars(&[1])],
                edit: vec![kit, Target::ScoreStructure, bars(&[1, 3])],
            };
            let grant = desk.service.grant_work(&scope).unwrap();
            let id = desk.open(grant, Playability::Require);
            let added = desk.stage(
                id,
                [Command::AddStaff {
                    part: drums,
                    voices: 1,
                }],
            );
            let CommandResult::StaffAdded { staff, .. } = desk.change(id, added[0]).results()[0]
            else {
                panic!("expected a staff");
            };
            let voice = VoiceSlot::new(staff, VoiceNumber::new(1).unwrap());
            desk.stage(id, [hit(voice, 1)]);
            if let Some(second) = second {
                desk.stage(id, [second(voice, 3)]);
            }
            let silence = Command::RemapPercussion {
                part: drums,
                sound: kick,
                midi: None,
            };
            desk.try_stage(id, [silence])
        };
        let alone = told(None);
        assert!(matches!(alone, Err(WorkError::Command(_))), "{alone:?}");
        assert_eq!(told(Some(&hit)), Err(WorkError::Withheld));
        assert_eq!(told(Some(&flam)), Err(WorkError::Withheld));
    }
}

mod copies_and_the_parts_they_reach {
    use super::*;
    use librecompose_project_core::{CopyScope, MeasureFormPlacement};

    /// The MIDI numbers of the piano's two staves, low to high.
    fn piano(project: &Project) -> Vec<u8> {
        let mut notes: Vec<u8> = project
            .describe_notes()
            .filter(|note| note.part == part(PIANO))
            .filter_map(|note| note.midi())
            .collect();
        notes.sort_unstable();
        notes
    }

    fn copy_bar_one_onto_bar_two(scope: CopyScope) -> Command {
        Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope,
        }
    }

    /// In a version: the piano part is deleted, then bar 1 is copied onto bar
    /// 2 of all parts. The version shows one guitar event added by the copy.
    /// The copy alone builds on the deletion and must say so.
    #[test]
    fn a_copy_of_all_parts_requires_the_deletion_of_a_part_before_it() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let deletion = desk.stage(work, [Command::DeletePart { part: part(PIANO) }]);
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
        assert_eq!(desk.change(work, copy[0]).effect().events.len(), 1);
        let main = desk.state();
        assert_eq!(
            desk.select(work, &copy),
            Err(WorkError::MissingPrerequisites {
                change: copy[0],
                missing: deletion.clone(),
            })
        );
        assert_eq!(desk.state(), main);
        assert_eq!(piano(desk.service.snapshot()), [48, 60, 64]);
    }

    /// The copy lacks the deletion, and by hand the note that it copies moved
    /// to another fret. What it lacks is named first. Once the deletion is
    /// selected as well, the answer is what changed: the deletion read the
    /// whole document, and the copy the bar of that note.
    #[test]
    fn what_a_copy_lacks_is_named_before_what_changed_since_its_base() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let deletion = desk.stage(work, [Command::DeletePart { part: part(PIANO) }]);
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
        desk.edit([to_fret(note(G1), 1, 3)]);
        assert_eq!(
            desk.select(work, &copy),
            Err(WorkError::MissingPrerequisites {
                change: copy[0],
                missing: deletion.clone(),
            })
        );
        assert_eq!(
            desk.select(work, &[deletion[0], copy[0]]),
            Err(WorkError::BaseChanged {
                work,
                changed: vec![Dependency::Document, cell(GUITAR_STAFF, 1)],
            })
        );
    }

    /// The same with the piano named in the scope, after both of its staves
    /// were deleted in the version.
    #[test]
    fn a_copy_requires_the_deletion_of_the_staves_of_a_part_it_names() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let mut deletions = Vec::new();
        for staff in [PIANO_UPPER, PIANO_LOWER] {
            let staff = StaffId::new(staff).unwrap();
            deletions.extend(desk.stage(work, [Command::DeleteStaff { staff }]));
        }
        let scope = CopyScope::Parts(vec![part(GUITAR), part(PIANO)]);
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(scope)]);
        let main = desk.state();
        match desk.select(work, &copy) {
            Err(WorkError::MissingPrerequisites { change, missing }) => {
                assert_eq!(change, copy[0]);
                assert!(!missing.is_empty() && missing.iter().all(|id| deletions.contains(id)));
            }
            other => panic!("expected the missing deletions to be named, got {other:?}"),
        }
        assert_eq!(desk.state(), main);
        assert_eq!(piano(desk.service.snapshot()), [48, 60, 64]);
    }

    /// The musician deletes the piano, a grant that names it is issued, the
    /// copy of all parts is staged, and the musician takes the deletion back.
    /// The parts that the copy reaches have changed since the base.
    #[test]
    fn a_copy_of_all_parts_is_stale_once_a_part_came_back() {
        let mut desk = Desk::passage();
        desk.edit([Command::DeletePart { part: part(PIANO) }]);
        let work = desk.work(everything());
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
        desk.undo();
        assert_eq!(piano(desk.service.snapshot()), [48, 60, 64]);
        let main = desk.state();
        assert!(
            matches!(desk.select(work, &copy), Err(WorkError::BaseChanged { .. })),
            "a part came back since the base, so the copy is stale"
        );
        assert_eq!(desk.state(), main);
    }

    fn copy(source: &[u128], target: u128, scope: CopyScope) -> Command {
        Command::CopyMeasures {
            source: source.iter().map(|&number| bar(number)).collect(),
            target_start: bar(target),
            scope,
        }
    }

    fn guitar_alone() -> CopyScope {
        CopyScope::Parts(vec![part(GUITAR)])
    }

    fn held(project: &Project, voice: VoiceSlot) -> usize {
        project
            .score()
            .unwrap()
            .voice(voice)
            .unwrap()
            .events()
            .len()
    }

    /// One stage: the guitar loses its only staff, a bar goes in before bar
    /// 4, and bars 1 and 2 are copied onto bar 3 and the bar after it, for
    /// the guitar. The copy fills no voice, and which bars it would fill
    /// depends on the grid.
    fn a_copy_for_no_voice_after_a_new_bar(desk: &mut Desk) -> (WorkVersionId, [ChangeId; 3]) {
        let work = desk.work(everything());
        let staged = desk.stage(
            work,
            [
                Command::DeleteStaff {
                    staff: StaffId::new(GUITAR_STAFF).unwrap(),
                },
                Command::InsertMeasure {
                    before: Some(bar(4)),
                    length: OrdinaryLength::new(rational(4, 1)).unwrap(),
                    time_signature: None,
                    kind: MeasureKind::Regular,
                    form: MeasureFormPlacement::GridOnly,
                },
                copy(&[1, 2], 3, guitar_alone()),
            ],
        );
        let [deletion, inserted, copied] = staged[..] else {
            panic!("expected three changes, got {staged:?}");
        };
        (work, [deletion, inserted, copied])
    }

    /// Found by the independent review: the copy listed the deletion alone,
    /// and a selection of both was refused as not repeatable.
    #[test]
    fn a_copy_that_fills_no_voice_requires_the_new_bar_before_it() {
        let mut desk = Desk::passage();
        let (work, [deletion, inserted, copied]) = a_copy_for_no_voice_after_a_new_bar(&mut desk);
        // The new bar read the whole document, so it brings the deletion.
        assert_eq!(
            desk.change(work, copied).requires(),
            [inserted],
            "the copy read {:?}",
            desk.change(work, copied).effect().reads
        );
        let missing = Err(WorkError::MissingPrerequisites {
            change: copied,
            missing: vec![inserted],
        });
        assert_eq!(desk.select(work, &[deletion, copied]), missing);
        // The holder is told as much, and can bring what its copy lacks.
        let expected = desk.service.work(work).unwrap().revision();
        let mut delegate = desk.delegate(work);
        assert_eq!(
            delegate.select(work, expected, &[deletion, copied]),
            missing
        );
        assert!(desk.select(work, &[deletion, inserted, copied]).is_ok());
    }

    /// The deletion and the copy are two changes of one stage.
    #[test]
    fn a_copy_requires_the_deletion_of_its_own_stage() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let staged = desk.stage(
            work,
            [
                Command::DeletePart { part: part(PIANO) },
                copy_bar_one_onto_bar_two(CopyScope::AllParts),
            ],
        );
        assert_eq!(staged.len(), 2);
        let main = desk.state();
        assert_eq!(
            desk.select(work, &staged[1..]),
            Err(WorkError::MissingPrerequisites {
                change: staged[1],
                missing: staged[..1].to_vec(),
            })
        );
        assert_eq!(desk.state(), main);
    }

    /// The guitar loses its only staff in the version, so the copy of all
    /// parts fills bar 1 of the piano alone. On the project it would also
    /// empty bar 1 of the guitar.
    #[test]
    fn a_copy_of_all_parts_requires_the_deletion_of_the_only_staff_of_a_part() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let staff = StaffId::new(GUITAR_STAFF).unwrap();
        let deletion = desk.stage(work, [Command::DeleteStaff { staff }]);
        let copy = desk.stage(work, [copy(&[2], 1, CopyScope::AllParts)]);
        // The chord and the low note of the piano.
        assert_eq!(desk.change(work, copy[0]).effect().events.len(), 2);
        let main = desk.state();
        assert_eq!(
            desk.select(work, &copy),
            Err(WorkError::MissingPrerequisites {
                change: copy[0],
                missing: deletion,
            })
        );
        assert_eq!(desk.state(), main);
        assert_eq!(events(desk.service.snapshot(), GUITAR_STAFF).len(), 1);
    }

    /// The holder of the grant gets the same answer: it names its own
    /// changes and nothing else.
    #[test]
    fn a_delegate_is_told_which_deletion_its_copy_lacks() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let deletion = desk.stage(work, [Command::DeletePart { part: part(PIANO) }]);
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
        let expected = desk.service.work(work).unwrap().revision();
        let main = desk.state();
        assert_eq!(
            desk.delegate(work).select(work, expected, &copy),
            Err(WorkError::MissingPrerequisites {
                change: copy[0],
                missing: deletion,
            })
        );
        assert_eq!(desk.state(), main);
    }

    /// Without the piano, bars 3 and 2 are empty in every part, so the copy
    /// finds nothing to do and its change shows no difference at all. On the
    /// project it would empty bar 2 of the piano.
    #[test]
    fn a_copy_that_changes_nothing_requires_the_deletion_before_it() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let staged = desk.stage(
            work,
            [
                Command::DeletePart { part: part(PIANO) },
                copy(&[3], 2, CopyScope::AllParts),
            ],
        );
        let [deletion, copy] = staged[..] else {
            panic!("expected two changes, got {staged:?}");
        };
        let effect = desk.change(work, copy).effect();
        assert!(effect.events.is_empty() && effect.writes.is_empty());
        let main = desk.state();
        assert_eq!(
            desk.select(work, &[copy]),
            Err(WorkError::MissingPrerequisites {
                change: copy,
                missing: vec![deletion],
            })
        );
        assert_eq!(desk.state(), main);
        assert_eq!(piano(desk.service.snapshot()), [48, 60, 64]);
    }

    /// Bar 2 holds music of the piano. On the project the copy alone would
    /// make events that the version never showed, and the answer still names
    /// the deletion it lacks.
    #[test]
    fn a_copy_from_a_bar_with_music_of_the_deleted_part_names_the_deletion() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let deletion = desk.stage(work, [Command::DeletePart { part: part(PIANO) }]);
        let copy = desk.stage(work, [copy(&[1, 2], 3, CopyScope::AllParts)]);
        // The note of the guitar from bar 1.
        assert_eq!(desk.change(work, copy[0]).effect().events.len(), 1);
        let main = desk.state();
        assert_eq!(
            desk.select(work, &copy),
            Err(WorkError::MissingPrerequisites {
                change: copy[0],
                missing: deletion,
            })
        );
        assert_eq!(desk.state(), main);
    }

    /// A second bass with a note in bar 2 came and went by Undo before the
    /// grant, which names it all the same. Redo brings both back, and the
    /// copy would empty that bar.
    #[test]
    fn a_copy_of_all_parts_is_stale_once_redo_brought_a_part_back() {
        let mut desk = Desk::passage();
        let made = desk.edit([second_bass()]);
        let (second, voice) = added(&made);
        desk.edit([note_in_bar_two(voice)]);
        desk.undo();
        desk.undo();
        let work = desk.work(everything_and(second));
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
        desk.redo();
        desk.redo();
        let main = desk.state();
        assert_eq!(
            desk.select(work, &copy),
            Err(WorkError::BaseChanged {
                work,
                changed: vec![Dependency::ScoreStructure],
            })
        );
        assert_eq!(desk.state(), main);
        assert_eq!(held(desk.service.snapshot(), voice), 1);
    }

    /// Limited to the guitar, the copy never looks at the piano: it needs no
    /// deletion and leaves the piano as it is.
    #[test]
    fn a_copy_of_the_guitar_alone_is_selected_without_the_deletion() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        desk.stage(work, [Command::DeletePart { part: part(PIANO) }]);
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(guitar_alone())]);
        assert_eq!(desk.change(work, copy[0]).requires(), []);
        let proposal = desk.select(work, &copy).unwrap();
        desk.publish(proposal).unwrap();
        let project = desk.service.snapshot();
        assert_eq!(piano(project), [48, 60, 64]);
        assert_eq!(events(project, GUITAR_STAFF).len(), 2);
    }

    /// Selected together, the deletion and the copy do what the version
    /// showed.
    #[test]
    fn the_deletion_and_the_copy_together_do_what_the_version_showed() {
        let mut desk = Desk::passage();
        let work = desk.work(everything());
        let mut both = desk.stage(work, [Command::DeletePart { part: part(PIANO) }]);
        both.extend(desk.stage(work, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]));
        // The copy is listed first, and the deletion still applies first.
        both.reverse();
        let proposal = desk.select(work, &both).unwrap();
        desk.publish(proposal).unwrap();
        let shown = desk.service.work(work).unwrap().candidate();
        assert_eq!(desk.service.snapshot().score(), shown.score());
        assert_eq!(piano(desk.service.snapshot()), []);
        assert_eq!(events(desk.service.snapshot(), GUITAR_STAFF).len(), 2);
    }

    /// A copy that names its parts reads nothing of the others. By hand, a
    /// new part, a second voice in the piano and a second staff for the bass
    /// leave it fresh.
    #[test]
    fn a_copy_of_named_parts_stays_fresh_when_other_parts_change() {
        let grown = [
            second_bass(),
            Command::AddVoice {
                staff: StaffId::new(PIANO_UPPER).unwrap(),
                voice: VoiceNumber::new(2).unwrap(),
            },
            Command::AddStaff {
                part: part(BASS),
                voices: 1,
            },
        ];
        for by_hand in grown {
            let mut desk = Desk::passage();
            let work = desk.work(everything());
            let copy = desk.stage(work, [copy_bar_one_onto_bar_two(guitar_alone())]);
            desk.edit([by_hand.clone()]);
            let proposal = desk.select(work, &copy);
            let proposal = proposal.unwrap_or_else(|error| panic!("{by_hand:?}: {error:?}"));
            assert_eq!(desk.publish(proposal).unwrap().revision, Revision::new(2));
            assert_eq!(events(desk.service.snapshot(), GUITAR_STAFF).len(), 2);
            assert_eq!(piano(desk.service.snapshot()), [48, 60, 64]);
        }
    }

    /// The same three edits change which voices a copy of all parts fills.
    #[test]
    fn a_copy_of_all_parts_is_stale_when_any_part_gets_a_voice_or_a_staff() {
        let piano = Dependency::Instrument(part(PIANO));
        let bass = Dependency::Instrument(part(BASS));
        let grown = [
            (second_bass(), vec![Dependency::ScoreStructure]),
            (
                Command::AddVoice {
                    staff: StaffId::new(PIANO_UPPER).unwrap(),
                    voice: VoiceNumber::new(2).unwrap(),
                },
                vec![piano, Dependency::ScoreStructure],
            ),
            (
                Command::AddStaff {
                    part: part(BASS),
                    voices: 1,
                },
                vec![bass, Dependency::ScoreStructure],
            ),
        ];
        for (by_hand, changed) in grown {
            let mut desk = Desk::passage();
            let work = desk.work(everything());
            let copy = desk.stage(work, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
            desk.edit([by_hand]);
            assert_eq!(
                desk.select(work, &copy),
                Err(WorkError::BaseChanged { work, changed })
            );
        }
    }

    /// A part that is named without a staff has no voice for the copy to
    /// fill. By hand it gets a staff with a note in bar 2, which is within
    /// the grant and which the copy would now empty.
    #[test]
    fn a_copy_is_stale_once_a_part_it_names_got_its_first_staff() {
        let mut desk = Desk::start(passage_with_an_empty_part());
        let work = desk.work(everything_and(part(EMPTY)));
        let scope = CopyScope::Parts(vec![part(GUITAR), part(EMPTY)]);
        let copy = desk.stage(work, [copy_bar_one_onto_bar_two(scope)]);
        let made = desk.edit([Command::AddStaff {
            part: part(EMPTY),
            voices: 1,
        }]);
        let (_, voice) = added(&made);
        desk.edit([Command::InsertNote {
            voice,
            position: at(2, 0, 1),
            value: quarter(),
            input: NoteInput::Pitched {
                written: natural(Step::C, 4),
            },
        }]);
        let main = desk.state();
        assert_eq!(
            desk.select(work, &copy),
            Err(WorkError::BaseChanged {
                work,
                changed: vec![Dependency::Instrument(part(EMPTY))],
            })
        );
        assert_eq!(desk.state(), main);
        assert_eq!(held(desk.service.snapshot(), voice), 1);
    }

    fn propose(desk: &mut Desk, commands: impl IntoIterator<Item = Command>) -> ProposalId {
        let receipt = desk.submit(Action::Propose {
            commands: commands.into_iter().collect(),
            playability: Playability::Report,
        });
        match receipt.unwrap().outcome {
            Outcome::Proposed { proposal } => proposal,
            other => panic!("expected a proposal, got {other:?}"),
        }
    }

    /// The dependency belongs to the command, so a proposal made directly
    /// from a copy carries it as well.
    #[test]
    fn a_proposed_copy_of_all_parts_is_stale_after_a_part_was_added() {
        let mut desk = Desk::passage();
        let all = propose(&mut desk, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
        let named = propose(&mut desk, [copy_bar_one_onto_bar_two(guitar_alone())]);
        desk.edit([second_bass()]);
        assert_eq!(
            desk.service.review(all, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal: all,
                changed: vec![Dependency::ScoreStructure],
            })
        );
        assert_eq!(desk.publish(named).unwrap().revision, Revision::new(2));
        assert_eq!(events(desk.service.snapshot(), GUITAR_STAFF).len(), 2);
    }

    /// The only part of the score has no voice, so the copy fills nothing. It
    /// still read which parts there are.
    #[test]
    fn a_proposed_copy_of_all_parts_without_a_voice_is_stale_after_a_part_was_added() {
        let empty = Part::new(part(EMPTY), InstrumentAssignment::piano(), []).unwrap();
        let project = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            passage(None).timeline().clone(),
            Some(Score::new([empty]).unwrap()),
        )
        .unwrap();
        let mut desk = Desk::start(project);
        let proposal = propose(&mut desk, [copy_bar_one_onto_bar_two(CopyScope::AllParts)]);
        assert_eq!(desk.service.changed(proposal), Ok(Vec::new()));
        desk.edit([second_bass()]);
        assert_eq!(
            desk.service.changed(proposal),
            Ok(vec![Dependency::ScoreStructure])
        );
    }

    #[test]
    fn a_proposed_copy_is_stale_once_a_part_it_names_got_its_first_staff() {
        let mut desk = Desk::start(passage_with_an_empty_part());
        let scope = CopyScope::Parts(vec![part(GUITAR), part(EMPTY)]);
        let proposal = propose(&mut desk, [copy_bar_one_onto_bar_two(scope)]);
        desk.edit([Command::AddStaff {
            part: part(EMPTY),
            voices: 1,
        }]);
        assert_eq!(
            desk.service.review(proposal, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![Dependency::Instrument(part(EMPTY))],
            })
        );
    }

    /// The first copy of the batch reached a part without a voice, the second
    /// one the guitar. The proposal depends on what each of them reached.
    #[test]
    fn a_batch_of_two_copies_depends_on_what_each_of_them_reached() {
        let mut desk = Desk::start(passage_with_an_empty_part());
        let empty = CopyScope::Parts(vec![part(EMPTY)]);
        let proposal = propose(
            &mut desk,
            [
                copy_bar_one_onto_bar_two(empty),
                copy_bar_one_onto_bar_two(guitar_alone()),
            ],
        );
        assert_eq!(desk.service.changed(proposal), Ok(Vec::new()));
        desk.edit([Command::AddStaff {
            part: part(EMPTY),
            voices: 1,
        }]);
        assert_eq!(
            desk.service.changed(proposal),
            Ok(vec![Dependency::Instrument(part(EMPTY))])
        );
    }

    /// One edit adds two parts. Undo takes both away and Redo brings equal
    /// ones back, so a note proposed for either is stale by the instrument of
    /// its part.
    #[test]
    fn notes_proposed_for_two_new_parts_are_stale_once_the_parts_went_and_came_back() {
        let mut desk = Desk::passage();
        let receipt = desk.edit([second_bass(), second_bass()]);
        let Outcome::Edited { results, .. } = receipt.outcome else {
            panic!("expected an edit");
        };
        let proposals: Vec<(PartId, ProposalId)> = results
            .iter()
            .map(|result| {
                let CommandResult::PartAdded { part, staves } = result else {
                    panic!("expected a part, got {result:?}");
                };
                let voice = VoiceSlot::new(staves[0], VoiceNumber::new(1).unwrap());
                (*part, propose(&mut desk, [note_in_bar_two(voice)]))
            })
            .collect();
        assert_eq!(proposals.len(), 2);
        desk.undo();
        desk.redo();
        for (part, proposal) in proposals {
            assert_eq!(
                desk.service.changed(proposal),
                Ok(vec![Dependency::Instrument(part)])
            );
        }
    }

    /// A copy for a part without a voice fills nothing, and still names the
    /// bars it would fill. By hand a bar goes in among them.
    #[test]
    fn a_proposed_copy_that_fills_no_voice_is_stale_once_the_grid_changed() {
        let mut desk = Desk::start(passage_with_an_empty_part());
        let scope = CopyScope::Parts(vec![part(EMPTY)]);
        let proposal = propose(&mut desk, [copy(&[1, 2], 3, scope)]);
        assert_eq!(desk.service.changed(proposal), Ok(Vec::new()));
        desk.edit([Command::InsertMeasure {
            before: Some(bar(4)),
            length: OrdinaryLength::new(rational(4, 1)).unwrap(),
            time_signature: None,
            kind: MeasureKind::Regular,
            form: MeasureFormPlacement::GridOnly,
        }]);
        assert_eq!(desk.service.changed(proposal), Ok(vec![Dependency::Grid]));
    }
}
