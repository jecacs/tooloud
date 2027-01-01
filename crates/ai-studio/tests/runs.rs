//! Acceptance tests for AI1 runs: a scripted caller works on its own versions
//! of a passage within rights, limits and a deadline, and the musician keeps
//! what they choose.
//!
//! The clock, the sound and the render worker are deterministic stand-ins.
//! Every pitch, frame, revision and count is a literal worked out by hand.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use librecompose_ai_studio::{
    CallerId, Delivery, JobId, JobState, Limits, MockChangeId, MockCommand, MockDevice, MockError,
    MockRack, MockUnit, Percent, Permissions, Refusal, RenderTicket, Reply, Resource, Right,
    RunAction, RunKey, RunState, RunStatus, SoundId, StagedChange, Studio, Task, VersionState,
};
use librecompose_project_core::{
    Action, Alteration, Anchor, Capo, ChangeId, Clip, ClipId, Command, CommandError, Dependency,
    Dynamic, ElapsedTime, Event, EventId, Evidence, Fingering, Fret, InstrumentAssignment,
    KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Media, Note, NoteId, NoteInput,
    NoteValue, OperationId, OrdinaryLength, Outcome, Part, PartId, PerformancePosition,
    Playability, PlaybackEvent, Project, ProjectId, ProposalId, Rational, Receipt, Rejection,
    Request, ReviewId, Revision, SampleRate, Score, SessionId, Source, SourceFrame, SourceId,
    SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber, Target, TempoChange, TempoMap,
    TempoMark, Timeline, Track, TrackId, TransactionId, Voice, VoiceNumber, VoiceSlot, WorkError,
    WorkRevision, WorkScope, WorkVersionId, WrittenValue,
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

/// The adapter that the scripted caller uses.
const AGENT: CallerId = CallerId::new(0xA1);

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

fn at(number: u128, beat: i64) -> MeasurePosition {
    MeasurePosition::new(bar(number), LocalOffset::new(rational(beat, 1)).unwrap())
}

fn slot(staff: u128) -> VoiceSlot {
    VoiceSlot::new(StaffId::new(staff).unwrap(), VoiceNumber::new(1).unwrap())
}

fn natural(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Natural, octave).unwrap()
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn value(base: NoteValue) -> WrittenValue {
    WrittenValue::new(base, 0).unwrap()
}

fn g_major() -> KeySignature {
    KeySignature::new(1).unwrap()
}

/// Moves `g1` along the first string, spelled in G major.
fn g1_to(fret: u8) -> Command {
    Command::ChangeFret {
        note: note(G1),
        fingering: fingering(1, fret),
        key: g_major(),
    }
}

/// Inserts a quarter note on the bass in bar 3.
fn bass(beat: i64, string: u8, fret: u8) -> Command {
    Command::InsertNote {
        voice: slot(BASS_STAFF),
        position: at(3, beat),
        value: value(NoteValue::Quarter),
        input: NoteInput::Fret {
            fingering: fingering(string, fret),
            key: g_major(),
        },
    }
}

/// The bass C2 of alternative A: MIDI 36 on string 3, fret 3.
fn bass_c2() -> Command {
    bass(0, 3, 3)
}

/// The musician's own edit: the C4 of the piano becomes D4.
fn piano_d4() -> Command {
    Command::ChangeWrittenPitch {
        note: note(PIANO_C4),
        written: natural(Step::D, 4),
        string: None,
    }
}

/// Eight bars of 4/4 at 120, then 96 from bar 5.
///
/// `g1` opens bar 1 on the open first string of a standard guitar. Bar 2 of
/// the piano holds C4 and E4 above C3. The bass has no notes. A 48 kHz take of
/// 10 s starts at 8 s, exactly where bar 5 does.
fn passage(project: u128) -> Project {
    let four = OrdinaryLength::new(rational(4, 1)).unwrap();
    let mark = |per_minute| TempoMark::quarter(rational(per_minute, 1)).unwrap();
    let bar_five = PerformancePosition::new(rational(16, 1));
    let tempo = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, mark(120)),
        TempoChange::new(bar_five, mark(96)),
    ])
    .unwrap();
    let timeline = Timeline::new((1..=8).map(|number| Measure::new(bar(number), four)))
        .unwrap()
        .with_tempo(tempo);

    let staff = |id: u128, events: Vec<Event>| {
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        Staff::new(StaffId::new(id).unwrap(), [voice]).unwrap()
    };
    let g1 = Event::new(
        event(G1_EVENT),
        at(1, 0),
        value(NoteValue::Quarter),
        Note::fretted(note(G1), natural(Step::E, 4), fingering(1, 0)),
    )
    .unwrap();
    let chord = Event::chord(
        event(CHORD_EVENT),
        at(2, 0),
        value(NoteValue::Half),
        [
            Note::pitched(note(PIANO_C4), natural(Step::C, 4)),
            Note::pitched(note(PIANO_E4), natural(Step::E, 4)),
        ],
    )
    .unwrap();
    let low = Event::new(
        event(LOW_EVENT),
        at(2, 0),
        value(NoteValue::Whole),
        Note::pitched(note(PIANO_C3), natural(Step::C, 3)),
    )
    .unwrap();
    let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    let standard_bass = InstrumentAssignment::standard_bass(Capo::NONE).unwrap();
    let hands = [
        staff(PIANO_UPPER, vec![chord]),
        staff(PIANO_LOWER, vec![low]),
    ];
    let score = Score::new([
        Part::new(part(GUITAR), guitar, [staff(GUITAR_STAFF, vec![g1])]).unwrap(),
        Part::new(part(PIANO), InstrumentAssignment::piano(), hands).unwrap(),
        Part::new(part(BASS), standard_bass, [staff(BASS_STAFF, vec![])]).unwrap(),
    ])
    .unwrap();

    let take = SourceId::new(TAKE).unwrap();
    let rate = SampleRate::new(48_000).unwrap();
    let clip = Clip::new(
        ClipId::new(CLIP).unwrap(),
        take,
        SourceRange::new(SourceFrame::new(0), SourceFrame::new(480_000)).unwrap(),
        Anchor::Elapsed(ElapsedTime::from_seconds(rational(8, 1))),
    );
    let track = Track::new(TrackId::new(TRACK).unwrap(), [clip]).unwrap();
    let media = Media::new([Source::new(take, rate, 480_000).unwrap()], [track]).unwrap();
    Project::with_media(
        ProjectId::new(project).unwrap(),
        timeline,
        Some(score),
        media,
    )
    .unwrap()
}

/// The guitar in bar 1 and the bass in bar 3.
fn melody_and_bass() -> Vec<Target> {
    vec![only(GUITAR, 1), only(BASS, 3)]
}

fn only(id: u128, number: u128) -> Target {
    Target::Measures {
        part: part(id),
        measures: vec![bar(number)],
    }
}

/// Every right on the guitar in bar 1 and the bass in bar 3.
fn every_right() -> Permissions {
    Permissions {
        music: WorkScope {
            read: melody_and_bass(),
            edit: melody_and_bass(),
        },
        tune: vec![part(GUITAR)],
        propose: true,
        render: true,
    }
}

/// Three iterations, twelve commands, one job, 30 seconds and two seconds of
/// sound at 48 kHz.
const LIMITS: Limits = Limits {
    duration: Duration::from_secs(30),
    iterations: 3,
    commands: 12,
    jobs: 1,
    frames: 96_000,
};

/// Far more of everything than a test needs, to look at one limit alone.
const AMPLE: Limits = Limits {
    duration: Duration::from_secs(3_600),
    iterations: 1_000,
    commands: 1_000,
    jobs: 10,
    frames: 1_000_000_000,
};

fn frames(count: u64) -> NonZeroU64 {
    NonZeroU64::new(count).unwrap()
}

fn percent(value: u8) -> Percent {
    Percent::new(value).unwrap()
}

fn add(device: MockDevice) -> MockCommand {
    MockCommand::Add {
        part: part(GUITAR),
        device,
    }
}

fn set(device: MockDevice, amount: u8) -> MockCommand {
    MockCommand::Set {
        part: part(GUITAR),
        device,
        amount: percent(amount),
    }
}

/// A clock that moves only when a test says so, in milliseconds.
#[derive(Clone, Default)]
struct Clock(Arc<AtomicU64>);

impl Clock {
    fn set(&self, milliseconds: u64) {
        self.0.store(milliseconds, Ordering::Relaxed);
    }
}

/// The musician's side of a session, and the scripted caller next to it.
struct Desk {
    studio: Studio,
    clock: Clock,
    operations: u128,
}

impl Desk {
    fn new() -> Self {
        Self::of(PROJECT, SESSION)
    }

    fn of(project: u128, session: u128) -> Self {
        let clock = Clock::default();
        let shown = clock.clone();
        let session = SessionId::new(session).unwrap();
        Self {
            studio: Studio::new(passage(project), session, move || {
                Duration::from_millis(shown.0.load(Ordering::Relaxed))
            }),
            clock,
            operations: 0,
        }
    }

    fn operation(&mut self) -> OperationId {
        self.operations += 1;
        OperationId::new(self.operations).unwrap()
    }

    fn start(&mut self, permissions: Permissions, limits: Limits) -> RunKey {
        let task = Task {
            caller: AGENT,
            permissions,
            limits,
        };
        self.studio.start(&task).unwrap()
    }

    fn request(&mut self, action: Action) -> Request {
        Request {
            project: self.project().id(),
            session: self.studio.service().session(),
            expected: self.revision(),
            operation: self.operation(),
            action,
        }
    }

    /// A request of the musician.
    fn submit(&mut self, action: Action) -> Result<Receipt, CommandError> {
        let request = self.request(action);
        self.studio.submit(request)
    }

    fn edit(&mut self, command: Command) -> Receipt {
        self.submit(Action::Edit {
            commands: vec![command],
            playability: Playability::Report,
        })
        .unwrap()
    }

    /// Reviews the score of a proposal and approves it.
    fn publish(&mut self, proposal: ProposalId) -> Result<Receipt, CommandError> {
        let review = self.review(proposal);
        self.submit(Action::Approve { proposal, review })
    }

    fn review(&mut self, proposal: ProposalId) -> ReviewId {
        self.studio.review(proposal, Evidence::ScoreOnly).unwrap()
    }

    /// A request of the scripted caller under a new operation identity.
    fn ask(&mut self, key: RunKey, action: RunAction) -> Result<Reply, Refusal> {
        let operation = self.operation();
        self.studio.caller(AGENT).submit(key, operation, action)
    }

    /// Opens a work version, which must succeed.
    fn open(&mut self, key: RunKey, commands: Vec<Command>) -> (VersionState, Vec<ChangeId>) {
        staged(self.ask(key, open(commands)))
    }

    fn stage(&mut self, key: RunKey, on: VersionState, commands: Vec<Command>) -> VersionState {
        staged(self.ask(key, RunAction::Stage { on, commands })).0
    }

    fn render(&mut self, key: RunKey, of: VersionState, count: u64) -> Result<JobId, Refusal> {
        let frames = frames(count);
        match self.ask(key, RunAction::Render { of, frames })? {
            Reply::Rendering { job } => Ok(job),
            other => panic!("expected a job, got {other:?}"),
        }
    }

    fn ticket(&mut self, job: JobId) -> RenderTicket {
        self.studio.ticket(job).unwrap()
    }

    fn status(&mut self, key: RunKey) -> RunStatus {
        self.studio.status(key.run).unwrap()
    }

    /// The iterations, commands and frames that are left.
    fn left(&mut self, key: RunKey) -> (u64, u64, u64) {
        let left = self.status(key).left;
        (left.iterations, left.commands, left.frames)
    }

    fn project(&self) -> &Project {
        self.studio.service().snapshot()
    }

    fn revision(&self) -> Revision {
        self.studio.service().revision()
    }

    fn undo_stack(&self) -> Vec<TransactionId> {
        self.studio.service().undo_stack().collect()
    }

    /// The music, revision and both history stacks of the project.
    fn state(&self) -> (Project, Vec<TransactionId>, Vec<TransactionId>) {
        let service = self.studio.service();
        (
            service.snapshot().clone(),
            service.undo_stack().collect(),
            service.redo_stack().collect(),
        )
    }
}

fn open(commands: Vec<Command>) -> RunAction {
    RunAction::Open {
        playability: Playability::Report,
        commands,
    }
}

#[track_caller]
fn staged(reply: Result<Reply, Refusal>) -> (VersionState, Vec<ChangeId>) {
    match reply {
        Ok(Reply::Staged { state, changes }) => {
            (state, changes.iter().map(|change| change.id).collect())
        }
        other => panic!("expected a stage, got {other:?}"),
    }
}

#[track_caller]
fn tuned(reply: Result<Reply, Refusal>) -> (VersionState, Vec<MockChangeId>) {
    match reply {
        Ok(Reply::Tuned { state, changes }) => (state, changes),
        other => panic!("expected a new sound, got {other:?}"),
    }
}

#[track_caller]
fn proposed(reply: Result<Reply, Refusal>) -> ProposalId {
    match reply {
        Ok(Reply::Proposed { proposal }) => proposal,
        other => panic!("expected a proposal, got {other:?}"),
    }
}

fn midi(project: &Project, id: u128) -> u8 {
    project.describe_note(note(id)).unwrap().midi().unwrap()
}

/// The notes of the bass, by event, position in bar 3 and MIDI number.
fn bass_line(project: &Project) -> Vec<(EventId, MeasurePosition, u8)> {
    let voice = project.score().unwrap().voice(slot(BASS_STAFF)).unwrap();
    let events = voice.events().iter();
    events
        .map(|event| {
            let sounding = project.describe_note(event.notes()[0].id()).unwrap();
            (event.id(), event.position(), sounding.midi().unwrap())
        })
        .collect()
}

mod walkthrough {
    use super::*;

    /// “Try two endings. I want to keep just the guitar change from A. While
    /// you work, I will edit the piano myself.”
    #[test]
    fn the_musician_keeps_one_change_of_two_endings() {
        let mut desk = Desk::new();
        let opened = desk.state();
        let key = desk.start(every_right(), LIMITS);

        // The caller tries two endings and offers the second one whole.
        let view = desk.studio.caller(AGENT).read(key, None).unwrap();
        let heard: Vec<_> = view.notes.iter().map(|entry| entry.midi()).collect();
        assert_eq!(heard, [Some(64)]);
        let (a, from_a) = desk.open(key, vec![g1_to(2), bass_c2()]);
        let (b, from_b) = desk.open(key, vec![g1_to(3)]);
        let offered_b = proposed(desk.ask(
            key,
            RunAction::Propose {
                from: b,
                changes: from_b.clone(),
            },
        ));
        let work = |desk: &Desk, of: VersionState| {
            let work = desk.studio.service().work(of.version).unwrap();
            (work.base().clone(), work.candidate().clone())
        };
        let (base, ending_a) = work(&desk, a);
        assert_eq!(base, opened.0);
        let shown = ending_a.describe_note(note(G1)).unwrap();
        let f_sharp = SpelledPitch::new(Step::F, Alteration::Sharp, 5).unwrap();
        assert_eq!((shown.written(), shown.midi()), (Some(f_sharp), Some(66)));
        let line = bass_line(&ending_a);
        assert_eq!((line.len(), line[0].1, line[0].2), (1, at(3, 0), 36));
        let (_, ending_b) = work(&desk, b);
        let shown = ending_b.describe_note(note(G1)).unwrap();
        assert_eq!(
            (shown.written(), shown.midi()),
            (Some(natural(Step::G, 5)), Some(67))
        );
        assert!(bass_line(&ending_b).is_empty());
        assert_eq!(desk.state(), opened);
        let review_b = desk.review(offered_b);

        // The musician edits the piano. Both versions keep their base.
        desk.edit(piano_d4());
        assert_eq!(desk.revision(), Revision::new(1));
        assert_eq!(desk.undo_stack().len(), 1);
        for of in [a, b] {
            assert_eq!(work(&desk, of).0, opened.0);
        }

        // They choose the guitar change of A, and nothing else.
        assert_eq!(from_a.len(), 2);
        let selected = desk.studio.select(a, &from_a[..1]).unwrap();
        let shown = desk.studio.service().proposal(selected).unwrap();
        assert_eq!(shown.selection().unwrap().changes, from_a[..1]);
        assert_eq!((shown.notes().len(), shown.events().len()), (1, 1));
        let result = shown.candidate().unwrap().clone();
        assert_eq!((midi(&result, G1), midi(&result, PIANO_C4)), (66, 62));
        assert!(bass_line(&result).is_empty());
        assert_eq!(desk.revision(), Revision::new(1));

        // The reply to the approval is lost, so they send it again.
        let review = desk.review(selected);
        let approve = desk.request(Action::Approve {
            proposal: selected,
            review,
        });
        let approved = desk.studio.submit(approve.clone()).unwrap();
        assert_eq!(desk.studio.submit(approve.clone()), Ok(approved.clone()));
        let transaction = approved.transaction().unwrap();
        assert_eq!(desk.revision(), Revision::new(2));
        assert_eq!(desk.undo_stack()[1..], [transaction]);
        assert_eq!(desk.project().score(), result.score());

        // The selection is spent, B is out of date and the operation is taken.
        let spent = Action::Approve {
            proposal: selected,
            review,
        };
        let refused = desk.submit(spent);
        let consumed = CommandError::ProposalConsumed {
            proposal: selected,
            transaction: Some(transaction),
        };
        assert_eq!(refused, Err(consumed));
        let late = desk.submit(Action::Approve {
            proposal: offered_b,
            review: review_b,
        });
        let guitar = Dependency::Cell {
            voice: slot(GUITAR_STAFF),
            measure: bar(1),
        };
        let stale = CommandError::StaleProposal {
            proposal: offered_b,
            changed: vec![guitar],
        };
        assert_eq!(late, Err(stale));
        let altered = Request {
            action: Action::Undo,
            ..approve.clone()
        };
        let conflict = CommandError::OperationConflict(approve.operation);
        assert_eq!(desk.studio.submit(altered), Err(conflict));
        assert_eq!(desk.revision(), Revision::new(2));

        // Undo takes back this change alone, and a late retry adds nothing.
        desk.submit(Action::UndoTransaction(transaction)).unwrap();
        assert_eq!(desk.revision(), Revision::new(3));
        let undone = desk.project();
        assert_eq!((midi(undone, G1), midi(undone, PIANO_C4)), (64, 62));
        let base_changed = Refusal::Project(WorkError::BaseChanged {
            work: b.version,
            changed: vec![guitar],
        });
        assert_eq!(desk.studio.select(b, &from_b), Err(base_changed));
        assert_eq!(desk.studio.submit(approve), Ok(approved));
        assert_eq!(desk.revision(), Revision::new(3));
        desk.submit(Action::Redo).unwrap();
        assert_eq!(desk.revision(), Revision::new(4));
        assert_eq!(desk.project().score(), result.score());

        // The take and its place are what they were.
        assert_eq!(desk.project().media(), opened.0.media());
        let rate = SampleRate::new(48_000).unwrap();
        let list = desk.project().playback(rate).unwrap();
        let clips: Vec<_> = list
            .events()
            .iter()
            .filter_map(|entry| match entry {
                PlaybackEvent::Clip { start, end, .. } => Some((start.get(), end.get())),
                PlaybackEvent::Attack { .. } => None,
            })
            .collect();
        assert_eq!(clips, [(384_000, 864_000)]);
    }

    #[test]
    fn a_later_iteration_builds_on_the_one_before() {
        let mut desk = Desk::new();
        let opened = desk.state();
        let key = desk.start(every_right(), LIMITS);
        let (first, inserted) = desk.open(key, vec![bass_c2()]);
        // The caller finds its new note by reading the version.
        let view = desk.studio.caller(AGENT).read(key, Some(first.version));
        let c2 = view.unwrap().notes[1].note;
        let d2 = Command::ChangeFret {
            note: c2,
            fingering: fingering(3, 5),
            key: g_major(),
        };
        let on = first;
        let commands = vec![d2];
        let reply = desk.ask(key, RunAction::Stage { on, commands }).unwrap();
        let Reply::Staged { state, changes } = reply else {
            panic!("expected a stage, got {reply:?}");
        };
        assert_eq!(state.revision, WorkRevision::new(2));
        let [
            StagedChange {
                commands: 1,
                requires,
                ..
            },
        ] = &changes[..]
        else {
            panic!("expected one change, got {changes:?}");
        };
        assert_eq!(*requires, inserted);

        // A third batch fails on its second member and changes nothing.
        let occupied = vec![g1_to(2), bass(0, 2, 2)];
        let failed = desk.ask(
            key,
            RunAction::Stage {
                on: state,
                commands: occupied,
            },
        );
        let line = |desk: &Desk| {
            let work = desk.studio.service().work(first.version).unwrap();
            bass_line(work.candidate())
        };
        let event = line(&desk)[0].0;
        let overlap = WorkError::from(CommandError::Rejected {
            command: 1,
            reason: Rejection::Overlap {
                voice: slot(BASS_STAFF),
                other: event,
            },
        });
        assert_eq!(failed, Err(Refusal::Project(overlap)));
        assert_eq!(desk.status(key).versions, [state]);
        assert_eq!(line(&desk), [(event, at(3, 0), 38)]);
        let work = desk.studio.service().work(first.version).unwrap();
        assert_eq!(midi(work.candidate(), G1), 64);
        assert_eq!(desk.state(), opened);
    }
}

mod rights {
    use super::*;

    #[test]
    fn each_right_is_denied_on_its_own() {
        type Strip = fn(&mut Permissions);
        let strips: [(Right, Strip); 5] = [
            (Right::Read, |held| held.music.read.clear()),
            (Right::Edit, |held| held.music.edit.clear()),
            (Right::Tune, |held| held.tune.clear()),
            (Right::Propose, |held| held.propose = false),
            (Right::Render, |held| held.render = false),
        ];
        for (missing, strip) in strips {
            let mut desk = Desk::new();
            // A run with every right prepares a version. Its rights are then
            // narrowed by one, and asking for all of them again gives nothing
            // back.
            let key = desk.start(every_right(), AMPLE);
            let (state, changes) = desk.open(key, vec![g1_to(2)]);
            let mut held = every_right();
            strip(&mut held);
            desk.studio.narrow(key.run, &held).unwrap();
            let key = desk.studio.narrow(key.run, &every_right()).unwrap();

            let read = desk.studio.caller(AGENT).read(key, None).map(|_| ());
            let mut results = vec![(Right::Read, read)];
            let tune = RunAction::Tune {
                on: state,
                commands: vec![add(MockDevice::Drive)],
            };
            let (from, of) = (state, state);
            let frames = frames(1);
            for (right, action) in [
                (Right::Edit, open(vec![g1_to(3)])),
                (Right::Propose, RunAction::Propose { from, changes }),
                (Right::Render, RunAction::Render { of, frames }),
                (Right::Tune, tune),
            ] {
                let left = desk.left(key);
                let result = desk.ask(key, action).map(|_| ());
                // A denied request costs nothing.
                assert_eq!(desk.left(key) == left, right == missing);
                results.push((right, result));
            }
            for (right, result) in results {
                let expected = match (missing, right) {
                    _ if right == missing => Err(Refusal::Denied(missing)),
                    // A proposal holds only what the run could still edit.
                    (Right::Edit, Right::Propose) => {
                        let grant = desk.studio.service().work(state.version).unwrap().grant();
                        let guitar = Dependency::Cell {
                            voice: slot(GUITAR_STAFF),
                            measure: bar(1),
                        };
                        let outside = CommandError::OutOfScope {
                            grant,
                            dependency: guitar,
                        };
                        Err(Refusal::from(outside))
                    }
                    _ => Ok(()),
                };
                assert_eq!(result, expected, "{right:?} without {missing:?}");
            }
        }
    }

    #[test]
    fn a_run_without_a_right_from_the_start_cannot_use_it() {
        let mut desk = Desk::new();
        let nothing = desk.start(Permissions::default(), AMPLE);
        assert_eq!(
            desk.studio.caller(AGENT).read(nothing, None),
            Err(Refusal::Denied(Right::Read))
        );
        assert_eq!(
            desk.ask(nothing, open(vec![])),
            Err(Refusal::Denied(Right::Edit))
        );
        assert!(desk.status(nothing).versions.is_empty());

        // A right to change the music is none to change the sound, also when
        // the request would change nothing.
        let music = WorkScope {
            read: vec![],
            edit: melody_and_bass(),
        };
        let editor = Permissions {
            music,
            ..Permissions::default()
        };
        let editor = desk.start(editor, AMPLE);
        let (on, changes) = desk.open(editor, vec![g1_to(2)]);
        let commands = vec![];
        for (right, action) in [
            (Right::Tune, RunAction::Tune { on, commands }),
            (Right::Propose, RunAction::Propose { from: on, changes }),
            (
                Right::Render,
                RunAction::Render {
                    of: on,
                    frames: frames(1),
                },
            ),
        ] {
            assert_eq!(desk.ask(editor, action), Err(Refusal::Denied(right)));
        }
    }

    #[test]
    fn a_reader_sees_its_bars_of_its_base_and_of_its_own_versions() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), AMPLE);
        let other = desk.start(every_right(), AMPLE);
        let (mine, _) = desk.open(key, vec![bass_c2()]);
        let (foreign, _) = desk.open(other, vec![g1_to(3)]);
        desk.edit(g1_to(5));
        desk.edit(piano_d4());

        let mut caller = desk.studio.caller(AGENT);
        let mut read = |version| {
            let view = caller.read(key, version).unwrap();
            let bars: Vec<_> = view
                .music
                .iter()
                .map(|entry| (entry.part, entry.measure, entry.events.len()))
                .collect();
            let notes: Vec<_> = view.notes.iter().map(|entry| entry.midi()).collect();
            assert!(view.tracks.is_empty() && view.tempo.is_none() && view.parts.is_none());
            (bars, notes)
        };
        // The base has neither the piano nor what the musician did since.
        let guitar = (part(GUITAR), bar(1), 1);
        assert_eq!(
            read(None),
            (vec![guitar, (part(BASS), bar(3), 0)], vec![Some(64)])
        );
        assert_eq!(
            read(Some(mine.version)),
            (
                vec![guitar, (part(BASS), bar(3), 1)],
                vec![Some(64), Some(36)]
            )
        );
        // A version of another run looks like a missing one.
        assert_eq!(
            caller.read(key, Some(foreign.version)),
            Err(Refusal::UnknownVersion(foreign.version))
        );
        let stolen = desk.ask(
            key,
            RunAction::Stage {
                on: foreign,
                commands: vec![g1_to(1)],
            },
        );
        assert_eq!(stolen, Err(Refusal::UnknownVersion(foreign.version)));
    }

    #[test]
    fn a_run_belongs_to_its_caller_its_session_and_its_project() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), AMPLE);
        let mut stranger = desk.studio.caller(CallerId::new(0xB2));
        assert_eq!(stranger.status(key), Err(Refusal::UnknownRun));
        assert_eq!(stranger.read(key, None), Err(Refusal::UnknownRun));
        let operation = OperationId::new(1).unwrap();
        assert_eq!(
            stranger.submit(key, operation, open(vec![g1_to(2)])),
            Err(Refusal::UnknownRun)
        );

        // A later session of the project gives its first run the same number.
        let mut later = Desk::of(PROJECT, SESSION + 1);
        let started = later.start(every_right(), AMPLE);
        assert_eq!(started.run, key.run);
        assert_eq!(
            later.ask(key, open(vec![g1_to(2)])),
            Err(Refusal::WrongSession)
        );
        let mut another = Desk::of(PROJECT + 1, SESSION);
        another.start(every_right(), AMPLE);
        assert_eq!(
            another.ask(key, open(vec![g1_to(2)])),
            Err(Refusal::WrongProject)
        );
        for desk in [desk, later, another] {
            assert_eq!(desk.revision(), Revision::INITIAL);
        }
    }

    #[test]
    fn a_job_belongs_to_the_run_that_started_it() {
        let mut desk = Desk::new();
        let mine = desk.start(every_right(), LIMITS);
        let other = desk.start(every_right(), LIMITS);
        let (of, _) = desk.open(mine, vec![g1_to(2)]);
        let job = desk.render(mine, of, 1).unwrap();
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(caller.job(mine, job), Ok(JobState::Running));
        assert_eq!(caller.job(other, job), Err(Refusal::UnknownJob(job)));
    }

    #[test]
    fn a_result_belongs_to_its_session_and_project() {
        // The first job of every session has the same number.
        let mut desks = [
            Desk::new(),
            Desk::of(PROJECT, SESSION + 1),
            Desk::of(PROJECT + 1, SESSION),
        ];
        let tickets = desks.each_mut().map(|desk| {
            let key = desk.start(every_right(), LIMITS);
            let (of, _) = desk.open(key, vec![g1_to(2)]);
            let job = desk.render(key, of, 1).unwrap();
            desk.ticket(job)
        });
        let job = tickets[0].job();
        assert!(tickets.iter().all(|ticket| ticket.job() == job));
        let [desk, _, _] = &mut desks;
        for (ticket, wrong) in [
            (&tickets[1], Refusal::WrongSession),
            (&tickets[2], Refusal::WrongProject),
        ] {
            assert_eq!(desk.studio.deliver(ticket, Delivery::Rendered), Err(wrong));
            assert_eq!(desk.studio.job(job), Some(JobState::Running));
        }
        desk.studio
            .deliver(&tickets[0], Delivery::Rendered)
            .unwrap();
        assert_eq!(desk.studio.job(job), Some(JobState::Finished));
    }

    #[test]
    fn a_command_outside_the_grant_fails_like_one_on_nothing() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), AMPLE);
        let hidden = piano_d4();
        let missing = Command::ChangeWrittenPitch {
            note: note(0x5FFF),
            written: natural(Step::D, 4),
            string: None,
        };
        for command in [hidden, missing] {
            let refused = desk.ask(key, open(vec![g1_to(2), command]));
            let outside = WorkError::OutOfScope { command: 1 };
            assert_eq!(refused, Err(Refusal::Project(outside)));
        }
        assert!(desk.status(key).versions.is_empty());
    }

    #[test]
    fn a_sound_right_covers_only_its_parts() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), AMPLE);
        let (on, _) = desk.open(key, vec![]);
        let elsewhere = MockCommand::Add {
            part: part(PIANO),
            device: MockDevice::Reverb,
        };
        let commands = vec![add(MockDevice::Reverb), elsewhere];
        assert_eq!(
            desk.ask(key, RunAction::Tune { on, commands }),
            Err(Refusal::Denied(Right::Tune))
        );
        assert_eq!(desk.status(key).versions, [on]);
    }

    #[test]
    fn the_debug_form_of_a_caller_shows_only_who_it_is() {
        let mut desk = Desk::new();
        desk.start(every_right(), LIMITS);
        assert_eq!(
            format!("{:?}", desk.studio.caller(AGENT)),
            format!("Caller {{ id: {AGENT:?}, .. }}")
        );
    }

    #[test]
    fn a_stale_offer_is_explained_only_by_music_that_the_run_may_read() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (a, changes) = desk.open(key, vec![g1_to(2)]);
        let offer = RunAction::Propose {
            from: a,
            changes: changes.clone(),
        };
        let stale = |changed: &[Dependency]| {
            Err(Refusal::Project(WorkError::BaseChanged {
                work: a.version,
                changed: changed.to_vec(),
            }))
        };

        // By hand, a second note in the bar, which the run may read.
        desk.edit(Command::InsertNote {
            voice: slot(GUITAR_STAFF),
            position: at(1, 1),
            value: value(NoteValue::Quarter),
            input: NoteInput::Fret {
                fingering: fingering(1, 3),
                key: g_major(),
            },
        });
        let bar = Dependency::Cell {
            voice: slot(GUITAR_STAFF),
            measure: bar(1),
        };
        assert_eq!(desk.ask(key, offer.clone()), stale(&[bar]));
        // Then the guitar gets a dynamic. The run reads the bar and not the
        // markings of the guitar, so it is no longer told why.
        let staff = slot(GUITAR_STAFF).staff();
        desk.edit(Command::SetDynamic {
            staff,
            position: at(1, 0),
            voice: None,
            dynamic: Dynamic::F,
        });
        let withheld = Err(Refusal::Project(WorkError::Withheld));
        assert_eq!(desk.ask(key, offer), withheld);
        // The musician is told of both.
        let markings = Dependency::StaffMarkings(staff);
        assert_eq!(
            desk.studio
                .select(a, &changes)
                .map_err(|refusal| match refusal {
                    Refusal::Project(WorkError::BaseChanged { changed, .. }) => changed,
                    other => panic!("expected stale work, got {other:?}"),
                }),
            Err(vec![bar, markings])
        );
        // Both offers were admitted, so each cost a command.
        assert_eq!(desk.left(key), (2, 9, 96_000));
    }
}

mod retries {
    use super::*;

    #[test]
    fn unsupported_work_reports_the_command_without_changing_charges() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), AMPLE);
        let operation = desk.operation();
        let ring = |target| Command::SetLetRing {
            note: target,
            enabled: true,
        };
        let request = open(vec![ring(note(G1))]);
        let before = desk.state();
        let budget = desk.left(key);
        let failed = desk
            .studio
            .caller(AGENT)
            .submit(key, operation, request.clone());
        assert_eq!(
            failed,
            Err(Refusal::Project(WorkError::UnsupportedCommand {
                command: 0
            }))
        );
        let charged = (budget.0 - 1, budget.1 - 1, budget.2);
        assert_eq!(desk.left(key), charged);
        assert_eq!(
            desk.studio.caller(AGENT).submit(key, operation, request),
            failed
        );
        assert_eq!(
            desk.studio
                .caller(AGENT)
                .submit(key, operation, open(vec![ring(note(PIANO_C4))])),
            Err(Refusal::OperationConflict(operation))
        );
        assert_eq!(desk.left(key), charged);
        assert_eq!(desk.ask(key, open(vec![ring(note(PIANO_C4))])), failed);
        assert_eq!(desk.left(key), (budget.0 - 2, budget.1 - 2, budget.2));
        assert_eq!(
            desk.ask(key, open(vec![piano_d4()])),
            Err(Refusal::Project(WorkError::OutOfScope { command: 0 }))
        );
        assert_eq!(desk.left(key), (budget.0 - 3, budget.1 - 3, budget.2));
        assert!(desk.status(key).versions.is_empty());
        let (version, changes) = desk.open(key, vec![g1_to(2)]);
        assert_eq!(changes.len(), 1);
        for first in [piano_d4(), g1_to(3)] {
            let failure = desk.ask(
                key,
                RunAction::Stage {
                    on: version,
                    commands: vec![first, ring(note(0xFFFF))],
                },
            );
            assert_eq!(
                failure,
                Err(Refusal::Project(WorkError::UnsupportedCommand {
                    command: 1
                }))
            );
            assert_eq!(desk.status(key).versions, [version]);
        }
        assert_eq!(desk.left(key), (budget.0 - 6, budget.1 - 8, budget.2));
        assert_eq!(desk.state(), before);
        desk.edit(ring(note(G1)));
        assert!(desk.project().describe_note(note(G1)).unwrap().let_ring());
    }

    #[test]
    fn an_identical_retry_returns_the_first_reply_and_costs_nothing() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let operation = desk.operation();
        let action = open(vec![g1_to(2), bass_c2()]);
        let mut caller = desk.studio.caller(AGENT);
        let first = caller.submit(key, operation, action.clone());
        let (state, _) = staged(first.clone());
        // The version moves on before the retry arrives.
        let moved = desk.stage(key, state, vec![g1_to(3)]);
        assert_eq!(desk.left(key), (1, 9, 96_000));
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(caller.submit(key, operation, action), first);
        assert_eq!(desk.left(key), (1, 9, 96_000));
        assert_eq!(desk.status(key).versions, [moved]);

        // Other arguments under the same identity are another request.
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(
            caller.submit(key, operation, open(vec![g1_to(2)])),
            Err(Refusal::OperationConflict(operation))
        );
        assert_eq!(desk.left(key), (1, 9, 96_000));
    }

    #[test]
    fn a_failure_is_charged_once_and_repeated_as_it_was() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let operation = desk.operation();
        // A guitar has six strings.
        let action = open(vec![g1_to(2), bass(0, 7, 1)]);
        let mut caller = desk.studio.caller(AGENT);
        let failed = caller.submit(key, operation, action.clone());
        assert!(
            matches!(
                &failed,
                Err(Refusal::Project(WorkError::Command(reason)))
                    if matches!(**reason, CommandError::Rejected { command: 1, .. })
            ),
            "{failed:?}"
        );
        assert_eq!(caller.submit(key, operation, action), failed);
        assert_eq!(desk.left(key), (2, 10, 96_000));
        // The failed first batch left no version behind. The service numbers
        // the versions of a session from 1.
        assert!(desk.status(key).versions.is_empty());
        let held = |desk: &Desk| {
            let service = desk.studio.service();
            (1..100)
                .filter(|&number| service.work(WorkVersionId::new(number).unwrap()).is_some())
                .count()
        };
        assert_eq!(held(&desk), 0);
        desk.open(key, vec![g1_to(2)]);
        assert_eq!(held(&desk), 1);
    }

    #[test]
    fn a_request_that_was_not_admitted_can_be_made_again() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (first, _) = desk.open(key, vec![g1_to(2)]);
        let second = desk.stage(key, first, vec![g1_to(3)]);
        let left = desk.left(key);

        // It names an old state of the version, so it costs nothing.
        let operation = desk.operation();
        let propose = |from| RunAction::Propose {
            from,
            changes: vec![],
        };
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(
            caller.submit(key, operation, propose(first)),
            Err(Refusal::Stale { current: second })
        );
        assert_eq!(desk.left(key), left);
        // The identity is still free, and this request is admitted. It fails
        // because it chooses nothing.
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(
            caller.submit(key, operation, propose(second)),
            Err(Refusal::Project(WorkError::NothingSelected))
        );
        assert_eq!(desk.left(key), (left.0, left.1 - 1, left.2));
    }

    #[test]
    fn a_retry_after_narrowing_tells_nothing_of_the_old_reply() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let operation = desk.operation();
        let action = open(vec![g1_to(2)]);
        let mut caller = desk.studio.caller(AGENT);
        caller.submit(key, operation, action.clone()).unwrap();
        let narrowed = desk.studio.narrow(key.run, &every_right()).unwrap();
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(
            caller.submit(key, operation, action.clone()),
            Err(Refusal::Superseded {
                current: narrowed.generation
            })
        );
        assert_eq!(
            caller.submit(narrowed, operation, action),
            Err(Refusal::OperationConflict(operation))
        );
        assert_eq!(desk.status(key).versions.len(), 1);
    }
}

mod limits {
    use super::*;

    fn over(resource: Resource, requested: u64, left: u64) -> Refusal {
        Refusal::OverBudget {
            resource,
            requested,
            left,
        }
    }

    #[test]
    fn the_third_iteration_is_the_last_on_any_version() {
        let mut desk = Desk::new();
        let limits = Limits {
            iterations: 3,
            ..AMPLE
        };
        let key = desk.start(every_right(), limits);
        let (a, _) = desk.open(key, vec![g1_to(2)]);
        let (b, _) = desk.open(key, vec![g1_to(3)]);
        let a = desk.stage(key, a, vec![bass_c2()]);
        let spent = over(Resource::Iterations, 1, 0);
        let tune = RunAction::Tune {
            on: b,
            commands: vec![add(MockDevice::Drive)],
        };
        for action in [
            open(vec![g1_to(4)]),
            RunAction::Stage {
                on: a,
                commands: vec![g1_to(4)],
            },
            RunAction::Stage {
                on: b,
                commands: vec![g1_to(4)],
            },
            tune,
        ] {
            assert_eq!(desk.ask(key, action), Err(spent.clone()));
        }
        assert_eq!(desk.status(key).versions, [a, b]);
    }

    #[test]
    fn the_twelfth_command_is_the_last() {
        let mut desk = Desk::new();
        let limits = Limits {
            commands: 12,
            ..AMPLE
        };
        let key = desk.start(every_right(), limits);
        let up_and_down = |count: u8| (0..count).map(|step| g1_to(1 + step % 2)).collect();
        let (state, _) = desk.open(key, up_and_down(5));
        let state = desk.stage(key, state, up_and_down(4));
        assert_eq!(desk.status(key).left.commands, 3);

        // Four commands do not fit into three. None of them runs, so no
        // identity is taken either.
        let line = vec![bass_c2(), bass(1, 3, 3), bass(2, 3, 3), bass(3, 3, 3)];
        let on = state;
        assert_eq!(
            desk.ask(key, RunAction::Stage { on, commands: line }),
            Err(over(Resource::Commands, 4, 3))
        );
        assert_eq!(desk.status(key).versions, [state]);
        let work = desk.studio.service().work(state.version).unwrap();
        assert!(bass_line(work.candidate()).is_empty());
        assert_eq!(work.changes().len(), 9);

        let state = desk.stage(key, state, up_and_down(3));
        let on = state;
        let commands = vec![g1_to(5)];
        assert_eq!(
            desk.ask(key, RunAction::Stage { on, commands }),
            Err(over(Resource::Commands, 1, 0))
        );
        // A proposal and a render count as commands too.
        let (from, of) = (state, state);
        let changes = vec![];
        for action in [
            RunAction::Propose { from, changes },
            RunAction::Render {
                of,
                frames: frames(1),
            },
        ] {
            assert_eq!(desk.ask(key, action), Err(over(Resource::Commands, 1, 0)));
        }
        assert_eq!(desk.status(key).versions, [state]);
    }

    #[test]
    fn a_second_job_is_busy_and_is_not_queued() {
        let mut desk = Desk::new();
        let limits = Limits { jobs: 1, ..AMPLE };
        let key = desk.start(every_right(), limits);
        let (state, _) = desk.open(key, vec![g1_to(2)]);
        let first = desk.render(key, state, 48_000).unwrap();
        let left = desk.left(key);
        assert_eq!(desk.render(key, state, 48_000), Err(Refusal::Busy));
        assert_eq!(desk.left(key), left);
        assert_eq!(desk.status(key).left.jobs, 0);

        let ticket = desk.ticket(first);
        desk.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        assert_eq!(desk.studio.job(first), Some(JobState::Finished));
        // Nothing started by itself. A new request does.
        assert_eq!(desk.status(key).left.jobs, 1);
        let second = desk.render(key, state, 48_000).unwrap();
        assert_ne!(second, first);
        assert_eq!(desk.studio.job(second), Some(JobState::Running));
    }

    #[test]
    fn two_seconds_of_sound_are_the_last() {
        let mut desk = Desk::new();
        let limits = Limits {
            frames: 96_000,
            ..AMPLE
        };
        let key = desk.start(every_right(), limits);
        let (state, _) = desk.open(key, vec![g1_to(2)]);
        for left in [48_000, 0] {
            desk.render(key, state, 48_000).unwrap();
            assert_eq!(desk.status(key).left.frames, left);
        }
        assert_eq!(
            desk.render(key, state, 1),
            Err(over(Resource::Frames, 1, 0))
        );
    }

    #[test]
    fn a_request_past_a_limit_is_told_so_while_the_only_job_is_taken() {
        // It can never pass, so it is not told to come back later.
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (a, _) = desk.open(key, vec![g1_to(2)]);
        desk.render(key, a, 48_000).unwrap();
        assert_eq!(
            desk.render(key, a, 48_001),
            Err(over(Resource::Frames, 48_001, 48_000))
        );
        assert_eq!(desk.render(key, a, 48_000), Err(Refusal::Busy));
        // Neither was admitted: one command for the version, one for the job.
        assert_eq!(desk.left(key), (2, 10, 48_000));
    }

    #[test]
    fn a_run_that_may_hold_no_job_has_no_right_to_render() {
        // Not busy: no later request could pass either.
        let mut desk = Desk::new();
        let limits = Limits { jobs: 0, ..AMPLE };
        let key = desk.start(every_right(), limits);
        let (state, _) = desk.open(key, vec![g1_to(2)]);
        let left = desk.left(key);
        let denied = Err(Refusal::Denied(Right::Render));
        assert_eq!(desk.render(key, state, 48_000), denied);
        // Nor does it matter how much the request would cost.
        assert_eq!(desk.render(key, state, u64::MAX), denied);
        assert_eq!(desk.left(key), left);
        assert_eq!(desk.status(key).left.jobs, 0);
    }

    #[test]
    fn an_offer_lists_no_more_changes_than_a_version_holds() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (a, changes) = desk.open(key, vec![g1_to(2)]);
        let offer = |count: usize| RunAction::Propose {
            from: a,
            changes: vec![changes[0]; count],
        };
        let operation = desk.operation();
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(
            caller.submit(key, operation, offer(1_025)),
            Err(Refusal::TooManyListed { limit: 1_024 })
        );
        // It was neither charged nor recorded: the same operation can carry
        // another request.
        assert_eq!(desk.left(key), (2, 11, 96_000));
        let mut caller = desk.studio.caller(AGENT);
        proposed(caller.submit(key, operation, offer(1_024)));
        assert_eq!(desk.left(key), (2, 10, 96_000));
    }

    #[test]
    fn a_count_of_frames_never_overflows() {
        let mut desk = Desk::new();
        let limits = Limits {
            frames: u64::MAX,
            ..AMPLE
        };
        let key = desk.start(every_right(), limits);
        let (state, _) = desk.open(key, vec![g1_to(2)]);
        desk.render(key, state, 1).unwrap();
        assert_eq!(
            desk.render(key, state, u64::MAX),
            Err(over(Resource::Frames, u64::MAX, u64::MAX - 1))
        );
        desk.render(key, state, u64::MAX - 1).unwrap();
        assert_eq!(desk.status(key).left.frames, 0);
    }

    #[test]
    fn a_request_before_the_deadline_passes_and_one_at_it_does_not() {
        let mut desk = Desk::new();
        desk.clock.set(5_000);
        let limits = Limits {
            duration: Duration::from_secs(30),
            ..AMPLE
        };
        let key = desk.start(every_right(), limits);
        desk.clock.set(34_999);
        let (state, changes) = desk.open(key, vec![g1_to(2)]);
        assert_eq!(desk.status(key).left.duration, Duration::from_millis(1));
        desk.clock.set(35_000);
        assert_eq!(desk.ask(key, open(vec![g1_to(3)])), Err(Refusal::Expired));
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(caller.status(key), Err(Refusal::Expired));
        assert_eq!(caller.read(key, None), Err(Refusal::Expired));
        assert_eq!(desk.studio.select(state, &changes), Err(Refusal::Expired));
        // A clock that jumps back gives no time back.
        desk.clock.set(0);
        assert_eq!(desk.ask(key, open(vec![g1_to(3)])), Err(Refusal::Expired));
        let status = desk.status(key);
        assert_eq!(
            (status.state, status.left.duration),
            (RunState::Expired, Duration::ZERO)
        );
        assert_eq!(status.versions, [state]);
        assert_eq!(desk.studio.cancel(key.run), Err(Refusal::Expired));
    }

    #[test]
    fn a_run_with_the_longest_duration_still_has_a_deadline() {
        let mut desk = Desk::new();
        desk.clock.set(1);
        let limits = Limits {
            duration: Duration::MAX,
            ..AMPLE
        };
        let key = desk.start(every_right(), limits);
        desk.clock.set(u64::MAX);
        assert_eq!(desk.status(key).state, RunState::Active);
    }

    #[test]
    fn failed_and_stopped_work_stays_charged() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (state, _) = desk.open(key, vec![g1_to(2)]);
        assert_eq!(desk.left(key), (2, 11, 96_000));
        // The bass has four strings.
        let on = state;
        let commands = vec![bass(0, 5, 0)];
        assert!(desk.ask(key, RunAction::Stage { on, commands }).is_err());
        assert_eq!(desk.left(key), (1, 10, 96_000));

        let failed = desk.render(key, state, 10_000).unwrap();
        let ticket = desk.ticket(failed);
        desk.studio.deliver(&ticket, Delivery::Failed).unwrap();
        assert_eq!(desk.studio.job(failed), Some(JobState::Failed));
        assert_eq!(desk.left(key), (1, 9, 86_000));

        let stopped = desk.render(key, state, 20_000).unwrap();
        let key = desk.studio.narrow(key.run, &every_right()).unwrap();
        assert_eq!(desk.studio.job(stopped), Some(JobState::Stopped));
        assert_eq!(desk.left(key), (1, 8, 66_000));
        assert_eq!(desk.status(key).left.jobs, 1);

        desk.render(key, state, 30_000).unwrap();
        desk.studio.cancel(key.run).unwrap();
        assert_eq!(desk.left(key), (1, 7, 36_000));
    }

    #[test]
    fn an_exhausted_run_gains_nothing_from_retries_sibling_versions_or_late_results() {
        let mut desk = Desk::new();
        let limits = Limits {
            iterations: 2,
            frames: 1_000,
            ..AMPLE
        };
        let key = desk.start(every_right(), limits);
        let (state, _) = desk.open(key, vec![g1_to(2)]);
        let operation = desk.operation();
        let action = open(vec![g1_to(3)]);
        let mut caller = desk.studio.caller(AGENT);
        let opened = caller.submit(key, operation, action.clone());
        let (sibling, _) = staged(opened.clone());
        let job = desk.render(key, state, 1_000).unwrap();
        let ticket = desk.ticket(job);
        // Three of the 1,000 commands are used, and all of the rest.
        assert_eq!(desk.left(key), (0, 997, 0));

        let mut caller = desk.studio.caller(AGENT);
        for _ in 0..3 {
            assert_eq!(caller.submit(key, operation, action.clone()), opened);
        }
        let batches = Err(over(Resource::Iterations, 1, 0));
        assert_eq!(desk.ask(key, action), batches);
        for on in [state, sibling] {
            let commands = vec![g1_to(4)];
            assert_eq!(desk.ask(key, RunAction::Stage { on, commands }), batches);
        }
        // The finished job leaves its place and none of its frames.
        desk.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        for of in [state, sibling] {
            let frames = over(Resource::Frames, 1, 0);
            assert_eq!(desk.render(key, of, 1), Err(frames));
        }
        assert_eq!(desk.left(key), (0, 997, 0));
        assert_eq!(desk.status(key).versions, [state, sibling]);
    }

    #[test]
    fn the_limits_of_one_run_do_not_touch_another() {
        let mut desk = Desk::new();
        let first = desk.start(every_right(), LIMITS);
        for _ in 0..3 {
            desk.open(first, vec![g1_to(2)]);
        }
        let second = desk.start(every_right(), LIMITS);
        assert_eq!(desk.left(first), (0, 9, 96_000));
        assert_eq!(desk.left(second), (3, 12, 96_000));
        desk.open(second, vec![g1_to(2)]);
    }
}

mod endings {
    use super::*;

    /// A studio whose clock shows 29.999 s and moves on by a millisecond each
    /// time it is read, with a run that started at 0 and has one version.
    fn at_the_last_millisecond() -> (Studio, RunKey, VersionState) {
        let time = Arc::new(AtomicU64::new(0));
        let ticking = Arc::new(AtomicU64::new(0));
        let (shown, step) = (time.clone(), ticking.clone());
        let session = SessionId::new(SESSION).unwrap();
        let mut studio = Studio::new(passage(PROJECT), session, move || {
            let step = step.load(Ordering::Relaxed);
            Duration::from_millis(shown.fetch_add(step, Ordering::Relaxed))
        });
        let task = Task {
            caller: AGENT,
            permissions: every_right(),
            limits: LIMITS,
        };
        let key = studio.start(&task).unwrap();
        let operation = OperationId::new(1).unwrap();
        let opened = studio
            .caller(AGENT)
            .submit(key, operation, open(vec![g1_to(2)]));
        let (version, _) = staged(opened);
        time.store(29_999, Ordering::Relaxed);
        ticking.store(1, Ordering::Relaxed);
        (studio, key, version)
    }

    #[test]
    fn a_request_is_judged_at_one_moment() {
        // The render is asked for in the last millisecond, so it starts. The
        // next call finds the deadline passed and stops it with the run.
        let (mut studio, key, version) = at_the_last_millisecond();
        let render = RunAction::Render {
            of: version,
            frames: frames(48_000),
        };
        let operation = OperationId::new(2).unwrap();
        let reply = studio.caller(AGENT).submit(key, operation, render);
        let Ok(Reply::Rendering { job }) = reply else {
            panic!("expected a job, got {reply:?}");
        };
        assert_eq!(studio.job(job), Some(JobState::Stopped));
        assert!(studio.ticket(job).is_none());
        assert_eq!(studio.status(key.run).unwrap().state, RunState::Expired);

        // A status that is asked for in the last millisecond is of a run that
        // is still active.
        let (mut studio, key, _) = at_the_last_millisecond();
        let status = studio.caller(AGENT).status(key).unwrap();
        assert_eq!(status.state, RunState::Active);
        assert_eq!(status.left.duration, Duration::from_millis(1));
        assert_eq!(studio.caller(AGENT).status(key), Err(Refusal::Expired));
    }

    /// A run with one version, a reviewed selection of it and a render job.
    fn in_flight(desk: &mut Desk) -> (RunKey, VersionState, ProposalId, ReviewId, RenderTicket) {
        let key = desk.start(every_right(), LIMITS);
        let (state, changes) = desk.open(key, vec![g1_to(2), bass_c2()]);
        let proposal = desk.studio.select(state, &changes).unwrap();
        let review = desk.review(proposal);
        let job = desk.render(key, state, 48_000).unwrap();
        let ticket = desk.ticket(job);
        (key, state, proposal, review, ticket)
    }

    /// Checks that nothing of an ended run can still happen, and that its last
    /// version can still be looked at.
    #[track_caller]
    fn assert_over(
        desk: &mut Desk,
        reason: &Refusal,
        (key, state, proposal, review, ticket): (
            RunKey,
            VersionState,
            ProposalId,
            ReviewId,
            RenderTicket,
        ),
    ) {
        let before = desk.state();
        // The worker sees that it was stopped, and its result is refused.
        assert!(ticket.is_stopped());
        assert!(desk.studio.ticket(ticket.job()).is_none());
        assert_eq!(desk.studio.job(ticket.job()), Some(JobState::Stopped));
        assert_eq!(
            desk.studio.deliver(&ticket, Delivery::Rendered),
            Err(reason.clone())
        );
        assert_eq!(desk.studio.job(ticket.job()), Some(JobState::Stopped));

        // Neither the old review nor a new one leads to a publication.
        let revoked = CommandError::GrantRevoked(
            desk.studio
                .service()
                .proposal(proposal)
                .unwrap()
                .grant()
                .unwrap(),
        );
        let approve = Action::Approve { proposal, review };
        assert_eq!(desk.submit(approve), Err(revoked.clone()));
        if let Ok(review) = desk.studio.review(proposal, Evidence::ScoreOnly) {
            let approve = Action::Approve { proposal, review };
            assert_eq!(desk.submit(approve), Err(revoked));
        }
        let changes: Vec<ChangeId> = {
            let work = desk.studio.service().work(state.version).unwrap();
            work.changes().iter().map(|change| change.id()).collect()
        };
        assert_eq!(desk.studio.select(state, &changes), Err(reason.clone()));
        let sound = desk.studio.sound();
        let audition = desk.studio.audition(proposal, sound, frames(1));
        assert_eq!(audition, Err(reason.clone()));
        let sound = desk.studio.select_sound(state, &[]);
        assert_eq!(sound, Err(reason.clone()));
        let narrowed = desk.studio.narrow(key.run, &every_right());
        assert_eq!(narrowed, Err(reason.clone()));
        assert_eq!(desk.studio.cancel(key.run), Err(reason.clone()));

        // The caller gets nothing any more.
        assert_eq!(desk.ask(key, open(vec![g1_to(1)])), Err(reason.clone()));
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(caller.status(key), Err(reason.clone()));
        assert_eq!(caller.read(key, Some(state.version)), Err(reason.clone()));
        assert_eq!(caller.job(key, ticket.job()), Err(reason.clone()));

        assert_eq!(desk.state(), before);
        assert_eq!(desk.status(key).versions, [state]);
        // Nothing of the run can start any more: no time and no job is left.
        let left = desk.status(key).left;
        assert_eq!((left.duration, left.jobs), (Duration::ZERO, 0));
        let work = desk.studio.service().work(state.version).unwrap();
        assert_eq!(midi(work.candidate(), G1), 66);
        assert_eq!(bass_line(work.candidate()).len(), 1);
    }

    #[test]
    fn a_cancelled_run_stops_its_job_and_can_no_longer_publish() {
        let mut desk = Desk::new();
        let run = in_flight(&mut desk);
        assert!(!run.4.is_stopped());
        desk.studio.cancel(run.0.run).unwrap();
        assert_eq!(desk.status(run.0).state, RunState::Cancelled);
        assert_over(&mut desk, &Refusal::Cancelled, run);
    }

    #[test]
    fn an_ended_run_has_no_time_and_no_job_left() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        desk.open(key, vec![g1_to(2)]);
        let unused = desk.left(key);
        desk.clock.set(10_000);
        let status = desk.status(key);
        assert_eq!(
            (status.left.duration, status.left.jobs),
            (Duration::from_secs(20), 1)
        );
        desk.studio.cancel(key.run).unwrap();
        // Also when the clock goes on, past the deadline it had.
        for now in [10_000, 20_000, 40_000] {
            desk.clock.set(now);
            let status = desk.status(key);
            assert_eq!(status.state, RunState::Cancelled);
            assert_eq!(
                (status.left.duration, status.left.jobs),
                (Duration::ZERO, 0)
            );
            // What it did not use is still told.
            assert_eq!(desk.left(key), unused);
        }
    }

    #[test]
    fn an_expired_run_stops_its_job_and_can_no_longer_publish() {
        let mut desk = Desk::new();
        let run = in_flight(&mut desk);
        // The deadline passes between dispatch and delivery, and between the
        // review and its approval. The first call to notice is an approval.
        desk.clock.set(30_000);
        let approve = Action::Approve {
            proposal: run.2,
            review: run.3,
        };
        assert!(matches!(
            desk.submit(approve),
            Err(CommandError::GrantRevoked(_))
        ));
        assert_eq!(desk.status(run.0).state, RunState::Expired);
        assert_over(&mut desk, &Refusal::Expired, run);
    }

    #[test]
    fn whatever_asks_first_after_the_deadline_finds_the_run_over() {
        type Ask = fn(&mut Desk, RunKey, VersionState, ProposalId, &RenderTicket) -> bool;
        let asks: [Ask; 13] = [
            |desk, _, _, _, ticket| desk.studio.ticket(ticket.job()).is_none(),
            |desk, _, _, _, ticket| desk.studio.job(ticket.job()) == Some(JobState::Stopped),
            |desk, _, _, _, ticket| {
                desk.studio.deliver(ticket, Delivery::Rendered) == Err(Refusal::Expired)
            },
            |desk, _, state, _, _| desk.studio.select(state, &[]) == Err(Refusal::Expired),
            |desk, key, _, _, _| desk.studio.cancel(key.run) == Err(Refusal::Expired),
            |desk, key, _, _, _| desk.studio.caller(AGENT).status(key) == Err(Refusal::Expired),
            |desk, key, _, _, _| {
                let read = desk.studio.caller(AGENT).read(key, None);
                read == Err(Refusal::Expired)
            },
            |desk, key, _, _, _| desk.status(key).state == RunState::Expired,
            |desk, key, _, _, _| {
                desk.studio.narrow(key.run, &every_right()) == Err(Refusal::Expired)
            },
            |desk, _, state, _, _| desk.studio.select_sound(state, &[]) == Err(Refusal::Expired),
            |desk, _, _, _, _| {
                desk.studio.set_sound(MockRack::default());
                true
            },
            |desk, _, _, proposal, _| {
                let sound = desk.studio.sound();
                desk.studio.audition(proposal, sound, frames(1)) == Err(Refusal::Expired)
            },
            // A review is of work that can no longer be approved.
            |desk, _, _, proposal, _| {
                let shown = desk.studio.service().proposal(proposal).unwrap();
                let revoked = CommandError::GrantRevoked(shown.grant().unwrap());
                desk.studio.review(proposal, Evidence::ScoreOnly) == Err(revoked.into())
            },
        ];
        for (index, ask) in asks.into_iter().enumerate() {
            let mut desk = Desk::new();
            let (key, state, proposal, _, ticket) = in_flight(&mut desk);
            desk.clock.set(30_000);
            assert!(!ticket.is_stopped());
            assert!(
                ask(&mut desk, key, state, proposal, &ticket),
                "question {index}"
            );
            assert!(ticket.is_stopped());
        }
    }

    #[test]
    fn a_result_and_an_approval_just_before_the_deadline_count() {
        let mut desk = Desk::new();
        let (_, _, proposal, review, ticket) = in_flight(&mut desk);
        desk.clock.set(29_999);
        desk.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        desk.submit(Action::Approve { proposal, review }).unwrap();
        assert_eq!(midi(desk.project(), G1), 66);
        // The job is done, not stopped, also once the run is over.
        for time in [29_999, 30_000] {
            desk.clock.set(time);
            assert_eq!(desk.studio.job(ticket.job()), Some(JobState::Finished));
            assert!(!ticket.is_stopped());
        }
    }

    #[test]
    fn published_work_outlives_its_run() {
        for expire in [false, true] {
            let mut desk = Desk::new();
            let (key, _, proposal, review, _) = in_flight(&mut desk);
            let approve = desk.request(Action::Approve { proposal, review });
            let receipt = desk.studio.submit(approve.clone()).unwrap();
            let published = desk.state();
            if expire {
                desk.clock.set(30_000);
            } else {
                desk.studio.cancel(key.run).unwrap();
            }
            assert_eq!(desk.studio.submit(approve), Ok(receipt.clone()));
            assert_eq!(desk.state(), published);
            assert_ne!(desk.status(key).state, RunState::Active);
            // It is still one Undo step.
            let transaction = receipt.transaction().unwrap();
            desk.submit(Action::UndoTransaction(transaction)).unwrap();
            assert_eq!(midi(desk.project(), G1), 64);
        }
    }

    #[test]
    fn a_later_edit_protects_itself_from_a_targeted_undo() {
        let mut desk = Desk::new();
        let (_, _, proposal, review, _) = in_flight(&mut desk);
        let approved = desk.submit(Action::Approve { proposal, review }).unwrap();
        let later = desk.edit(piano_d4());
        let before = desk.state();
        let requested = approved.transaction().unwrap();
        assert_eq!(
            desk.submit(Action::UndoTransaction(requested)),
            Err(CommandError::NotHistoryHead {
                requested,
                head: later.transaction(),
            })
        );
        assert_eq!(desk.state(), before);
        assert_eq!(before.1, [requested, later.transaction().unwrap()]);
    }

    #[test]
    fn a_narrowed_run_needs_a_new_review_within_its_new_scope() {
        let mut desk = Desk::new();
        let (key, state, proposal, review, _) = in_flight(&mut desk);
        let before = desk.state();
        let guitar = Permissions {
            music: WorkScope {
                read: vec![only(GUITAR, 1)],
                edit: vec![only(GUITAR, 1)],
            },
            ..every_right()
        };
        let narrowed = desk.studio.narrow(key.run, &guitar).unwrap();
        assert_eq!(narrowed.generation.get(), 2);
        assert_eq!(
            desk.submit(Action::Approve { proposal, review }),
            Err(CommandError::ReviewRevoked(review))
        );
        // The proposal holds the bass, which the run lost.
        let grant = desk.studio.service().proposal(proposal).unwrap().grant();
        let outside = CommandError::OutOfScope {
            grant: grant.unwrap(),
            dependency: Dependency::Cell {
                voice: slot(BASS_STAFF),
                measure: bar(3),
            },
        };
        assert_eq!(
            desk.studio.audition(proposal, state.sound, frames(1)),
            Err(Refusal::from(outside.clone()))
        );
        assert_eq!(desk.publish(proposal), Err(outside));
        assert_eq!(desk.state(), before);

        // The guitar change alone is still within the scope.
        let work = desk.studio.service().work(state.version).unwrap();
        let guitar = work.changes()[0].id();
        let selected = desk.studio.select(state, &[guitar]).unwrap();
        desk.publish(selected).unwrap();
        assert_eq!(midi(desk.project(), G1), 66);
        assert!(bass_line(desk.project()).is_empty());
    }

    #[test]
    fn narrowing_gives_nothing_back() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        desk.open(key, vec![g1_to(2)]);
        let less = Permissions {
            render: false,
            ..every_right()
        };
        let key = desk.studio.narrow(key.run, &less).unwrap();
        let everything = Permissions {
            music: WorkScope {
                read: vec![only(PIANO, 2), only(GUITAR, 1)],
                edit: vec![only(PIANO, 2), only(GUITAR, 1)],
            },
            tune: vec![part(GUITAR), part(PIANO)],
            ..every_right()
        };
        let key = desk.studio.narrow(key.run, &everything).unwrap();
        assert_eq!(key.generation.get(), 3);
        assert_eq!(desk.left(key), (2, 11, 96_000));
        let (of, _) = desk.open(key, vec![g1_to(3)]);
        assert_eq!(desk.render(key, of, 1), Err(Refusal::Denied(Right::Render)));
        assert_eq!(
            desk.ask(key, open(vec![piano_d4()])),
            Err(Refusal::Project(WorkError::OutOfScope { command: 0 }))
        );
        let elsewhere = MockCommand::Add {
            part: part(PIANO),
            device: MockDevice::Drive,
        };
        let commands = vec![elsewhere];
        assert_eq!(
            desk.ask(key, RunAction::Tune { on: of, commands }),
            Err(Refusal::Denied(Right::Tune))
        );
    }

    #[test]
    fn a_result_of_an_old_generation_leaves_the_new_job_alone() {
        let mut desk = Desk::new();
        let (key, state, _, _, old) = in_flight(&mut desk);
        let key = desk.studio.narrow(key.run, &every_right()).unwrap();
        assert!(old.is_stopped());
        // Half of the frames that are left, so that one more is within the
        // limits.
        let job = desk.render(key, state, 24_000).unwrap();
        assert_eq!(
            desk.studio.deliver(&old, Delivery::Rendered),
            Err(Refusal::JobOver(old.job()))
        );
        // The new job keeps its place and its state.
        assert_eq!(desk.studio.job(job), Some(JobState::Running));
        assert_eq!(desk.render(key, state, 1), Err(Refusal::Busy));
        let new = desk.ticket(job);
        desk.studio.deliver(&new, Delivery::Rendered).unwrap();
        assert_eq!(desk.studio.job(old.job()), Some(JobState::Stopped));
    }
}

mod narrowing {
    use super::*;
    use librecompose_project_core::CopyScope;

    fn copy_guitar() -> Command {
        Command::CopyMeasures {
            source: vec![bar(1)],
            target_start: bar(2),
            scope: CopyScope::Parts(vec![part(GUITAR)]),
        }
    }

    fn copy_rights() -> Permissions {
        Permissions {
            music: WorkScope {
                read: vec![only(GUITAR, 1), only(GUITAR, 2), only(BASS, 3)],
                edit: vec![only(GUITAR, 2), only(BASS, 3)],
            },
            ..every_right()
        }
    }

    fn revoke_source(desk: &mut Desk, key: RunKey) -> RunKey {
        let mut restricted = copy_rights();
        restricted.music.read.remove(0);
        desk.studio.narrow(key.run, &restricted).unwrap()
    }

    #[test]
    fn losing_the_copy_source_blocks_a_new_stage_and_selection() {
        let mut desk = Desk::new();
        let key = desk.start(copy_rights(), AMPLE);
        let (from, changes) = desk.open(key, vec![copy_guitar(), bass_c2()]);
        let key = revoke_source(&mut desk, key);
        let before = desk.state();
        assert_eq!(
            desk.ask(
                key,
                RunAction::Stage {
                    on: from,
                    commands: vec![copy_guitar()]
                }
            ),
            Err(Refusal::from(WorkError::OutOfScope { command: 0 }))
        );
        assert_eq!(
            desk.ask(
                key,
                RunAction::Propose {
                    from,
                    changes: changes.clone()
                }
            ),
            Err(Refusal::from(WorkError::Withheld))
        );
        assert_eq!(
            desk.studio.select(from, &changes),
            Err(Refusal::from(WorkError::from(CommandError::OutOfScope {
                grant: desk.studio.service().work(from.version).unwrap().grant(),
                dependency: Dependency::Cell {
                    voice: slot(GUITAR_STAFF),
                    measure: bar(1)
                },
            })))
        );
        assert_eq!(desk.state(), before);
        assert_eq!(desk.revision(), Revision::new(0));
        assert_eq!(desk.status(key).versions, [from]);

        // The authorized bass change can still be selected on its own.
        let selected = proposed(desk.ask(
            key,
            RunAction::Propose {
                from,
                changes: vec![changes[1]],
            },
        ));
        assert_eq!(desk.publish(selected).unwrap().revision, Revision::new(1));
        let bass = bass_line(desk.project());
        assert_eq!(bass.len(), 1);
        assert_eq!((bass[0].1, bass[0].2), (at(3, 0), 36));
        assert_eq!(
            desk.project()
                .describe_notes()
                .filter(|n| n.part == part(GUITAR))
                .count(),
            1
        );
    }

    #[test]
    fn fresh_approval_cannot_publish_an_existing_proposal_after_losing_the_copy_source() {
        let first_job = {
            let mut control = Desk::new();
            let key = control.start(copy_rights(), AMPLE);
            let (from, changes) = control.open(key, vec![copy_guitar(), bass_c2()]);
            let proposal = control.studio.select(from, &changes).unwrap();
            control
                .studio
                .audition(proposal, from.sound, frames(1))
                .unwrap()
        };
        let mut desk = Desk::new();
        let key = desk.start(copy_rights(), AMPLE);
        let (from, changes) = desk.open(key, vec![copy_guitar(), bass_c2()]);
        let proposal = proposed(desk.ask(key, RunAction::Propose { from, changes }));
        let original_review = desk.review(proposal);
        let grant = desk
            .studio
            .service()
            .proposal(proposal)
            .unwrap()
            .grant()
            .unwrap();
        revoke_source(&mut desk, key);
        let before = desk.state();
        assert_eq!(
            desk.submit(Action::Approve {
                proposal,
                review: original_review
            }),
            Err(CommandError::ReviewRevoked(original_review))
        );
        let outside = CommandError::OutOfScope {
            grant,
            dependency: Dependency::Cell {
                voice: slot(GUITAR_STAFF),
                measure: bar(1),
            },
        };
        assert_eq!(
            desk.studio.audition(proposal, from.sound, frames(1)),
            Err(Refusal::from(outside.clone()))
        );
        assert_eq!(desk.studio.job(first_job), None);
        assert_eq!(desk.publish(proposal), Err(outside));
        assert_eq!(desk.state(), before);
        assert_eq!(desk.revision(), Revision::new(0));
        assert!(
            desk.studio
                .service()
                .proposal(proposal)
                .unwrap()
                .candidate()
                .is_some()
        );
    }

    #[test]
    fn dropping_the_studio_stops_pending_jobs_and_keeps_completed_tickets_finished() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (from, changes) = desk.open(key, vec![g1_to(2)]);
        let job = desk.render(key, from, 1).unwrap();
        let completed = desk.ticket(job);
        desk.studio.deliver(&completed, Delivery::Rendered).unwrap();

        let proposal = desk.studio.select(from, &changes).unwrap();
        let audition = desk
            .studio
            .audition(proposal, from.sound, frames(1))
            .unwrap();
        let trusted = desk.ticket(audition);
        let job = desk.render(key, from, 1).unwrap();
        let caller = desk.ticket(job);
        assert!(!trusted.is_stopped());
        assert!(!caller.is_stopped());

        drop(desk);
        assert!(!completed.is_stopped());
        assert!(trusted.is_stopped());
        assert!(caller.is_stopped());
    }

    #[test]
    fn losing_the_caller_render_right_leaves_no_jobs_available_and_preserves_audition() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (from, changes) = desk.open(key, vec![g1_to(2)]);
        let job = desk.render(key, from, 48_000).unwrap();
        let ticket = desk.ticket(job);
        let restricted = Permissions {
            render: false,
            ..every_right()
        };
        let initially_restricted = desk.start(restricted.clone(), LIMITS);
        assert_eq!(desk.status(initially_restricted).left.jobs, 0);

        let key = desk.studio.narrow(key.run, &restricted).unwrap();
        assert!(ticket.is_stopped());
        assert_eq!(
            desk.render(key, from, 1),
            Err(Refusal::Denied(Right::Render))
        );
        assert_eq!(desk.status(key).left.jobs, 0);
        assert_eq!(desk.status(key).left.frames, 48_000);

        let proposal = desk.studio.select(from, &changes).unwrap();
        let audition = desk
            .studio
            .audition(proposal, from.sound, frames(1))
            .unwrap();
        let ticket = desk.ticket(audition);
        desk.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        let review = desk.studio.review(proposal, Evidence::Audition).unwrap();
        let approved = desk.submit(Action::Approve { proposal, review }).unwrap();
        assert_eq!(approved.revision, Revision::new(1));
        assert_eq!(midi(desk.project(), G1), 66);
        assert_eq!(desk.undo_stack(), [approved.transaction().unwrap()]);
    }
}

mod sound {
    use super::*;

    fn rack(units: &[MockCommand]) -> MockRack {
        MockRack::default().with(units).unwrap()
    }

    /// Starts an audition and lets the worker finish it.
    fn hear(desk: &mut Desk, proposal: ProposalId, sound: SoundId) {
        let job = desk.studio.audition(proposal, sound, frames(48_000));
        let ticket = desk.ticket(job.unwrap());
        desk.studio.deliver(&ticket, Delivery::Rendered).unwrap();
    }

    #[test]
    fn a_control_needs_the_change_that_added_its_device() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (on, music) = desk.open(key, vec![g1_to(2)]);
        let commands = vec![
            add(MockDevice::Drive),
            add(MockDevice::Compressor),
            set(MockDevice::Drive, 40),
        ];
        let (state, changes) = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        // The music is what it was, and the sound is new.
        assert_eq!(state.revision, on.revision);
        assert_ne!(state.sound, on.sound);
        assert_eq!(desk.left(key), (1, 8, 96_000));
        let [drive, compressor, amount] = changes[..] else {
            panic!("expected three changes, got {changes:?}");
        };
        let requires: Vec<_> = desk
            .studio
            .mock_changes(state.version)
            .iter()
            .map(|change| (change.id, change.requires))
            .collect();
        assert_eq!(
            requires,
            [(drive, None), (compressor, None), (amount, Some(drive))]
        );

        let missing = MockError::MissingPrerequisite {
            change: amount,
            missing: drive,
        };
        assert_eq!(
            desk.studio.select_sound(state, &[amount]),
            Err(Refusal::Sound(missing))
        );
        let chosen = desk.studio.select_sound(state, &[amount, drive]).unwrap();
        let unit = MockUnit {
            part: part(GUITAR),
            device: MockDevice::Drive,
            amount: percent(40),
        };
        assert_eq!(desk.studio.rack(chosen).unwrap().units(), [unit]);
        // Neither the project nor the version took the chosen sound.
        assert!(
            desk.studio
                .rack(desk.studio.sound())
                .unwrap()
                .units()
                .is_empty()
        );
        assert_eq!(desk.status(key).versions, [state]);

        // The guitar change needs none of the sound changes.
        let selected = desk.studio.select(state, &music).unwrap();
        desk.publish(selected).unwrap();
        assert_eq!(midi(desk.project(), G1), 66);
        assert!(
            desk.studio
                .rack(desk.studio.sound())
                .unwrap()
                .units()
                .is_empty()
        );
    }

    #[test]
    fn a_batch_of_sound_changes_happens_whole_or_not_at_all() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (on, _) = desk.open(key, vec![]);
        let commands = vec![add(MockDevice::Drive), set(MockDevice::Reverb, 10)];
        assert_eq!(
            desk.ask(key, RunAction::Tune { on, commands }),
            Err(Refusal::Sound(MockError::NoDevice {
                part: part(GUITAR),
                device: MockDevice::Reverb,
            }))
        );
        assert_eq!(desk.status(key).versions, [on]);
        assert!(desk.studio.mock_changes(on.version).is_empty());
        assert_eq!(desk.left(key), (1, 10, 96_000));

        // A part has a device of a kind once.
        let commands = vec![add(MockDevice::Drive), add(MockDevice::Drive)];
        assert_eq!(
            desk.ask(key, RunAction::Tune { on, commands }),
            Err(Refusal::Sound(MockError::HasDevice {
                part: part(GUITAR),
                device: MockDevice::Drive,
            }))
        );
        assert_eq!(desk.status(key).versions, [on]);
    }

    #[test]
    fn a_control_goes_from_0_to_100_percent() {
        assert_eq!(Percent::new(100).map(Percent::get), Some(100));
        assert_eq!(Percent::new(101), None);
        // A new device starts at 0.
        assert_eq!(rack(&[add(MockDevice::Drive)]).units()[0].amount.get(), 0);
    }

    #[test]
    fn a_new_sound_moves_the_version_like_new_music_does() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), AMPLE);
        let (on, _) = desk.open(key, vec![g1_to(2)]);
        let commands = vec![add(MockDevice::Drive), set(MockDevice::Drive, 40)];
        let (current, first) = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        // The music is the same, but a request for the old sound is stale.
        let old = RunAction::Stage {
            on,
            commands: vec![g1_to(3)],
        };
        assert_eq!(desk.ask(key, old), Err(Refusal::Stale { current }));
        assert_eq!(desk.render(key, on, 1), Err(Refusal::Stale { current }));

        // Turning a control to where it stands changes nothing.
        let on = current;
        let commands = vec![set(MockDevice::Drive, 40)];
        let same = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        assert_eq!(same, (current, vec![]));
        // Turning it further builds on the last change of the device.
        let commands = vec![set(MockDevice::Drive, 60)];
        let (current, second) = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        assert_ne!(current.sound, on.sound);
        let changes = desk.studio.mock_changes(current.version);
        let requires: Vec<_> = changes.iter().map(|change| change.requires).collect();
        assert_eq!(requires, [None, Some(first[0]), Some(first[1])]);
        assert_eq!(changes[2].id, second[0]);
    }

    #[test]
    fn a_sound_is_chosen_from_the_changes_of_its_own_version() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), AMPLE);
        let (on, _) = desk.open(key, vec![]);
        let (other, _) = desk.open(key, vec![]);
        let tune = |on, device| RunAction::Tune {
            on,
            commands: vec![add(device)],
        };
        let (state, mine) = tuned(desk.ask(key, tune(on, MockDevice::Drive)));
        let (_, foreign) = tuned(desk.ask(key, tune(other, MockDevice::Reverb)));
        assert_eq!(
            desk.studio.select_sound(state, &[mine[0], foreign[0]]),
            Err(Refusal::Sound(MockError::UnknownChange(foreign[0])))
        );
        assert!(desk.studio.select_sound(state, &mine).is_ok());
    }

    #[test]
    fn an_audition_hears_exactly_the_selected_music_and_sound() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (on, music) = desk.open(key, vec![g1_to(2), bass_c2()]);
        let commands = vec![add(MockDevice::Drive), add(MockDevice::Reverb)];
        let (state, sounds) = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        desk.edit(piano_d4());
        let selected = desk.studio.select(state, &music[..1]).unwrap();
        let chosen = desk.studio.select_sound(state, &sounds[1..]).unwrap();
        let left = desk.left(key);
        let job = desk
            .studio
            .audition(selected, chosen, frames(24_000))
            .unwrap();
        let ticket = desk.ticket(job);
        let heard = ticket.music();
        assert_eq!((midi(heard, G1), midi(heard, PIANO_C4)), (66, 62));
        assert!(bass_line(heard).is_empty());
        let units = ticket.sound().units().iter().map(|unit| unit.device);
        assert_eq!(units.collect::<Vec<_>>(), [MockDevice::Reverb]);
        assert_eq!(ticket.frames(), frames(24_000));
        // The musician listens at no cost to the run. The job is not the
        // caller's: it looks like a missing one, and the caller can still
        // start its own.
        assert_eq!(desk.left(key), left);
        assert_eq!(desk.status(key).left.jobs, 1);
        assert_eq!(
            desk.studio.caller(AGENT).job(key, job),
            Err(Refusal::UnknownJob(job))
        );
        desk.render(key, state, 1).unwrap();
        assert_eq!(desk.status(key).left.jobs, 0);
        // An audition ends with the run like every other job of it.
        desk.studio.cancel(key.run).unwrap();
        assert!(ticket.is_stopped());
    }

    #[test]
    fn only_what_an_approval_would_publish_now_is_auditioned() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (state, changes) = desk.open(key, vec![g1_to(2)]);
        let sound = desk.studio.sound();
        let second = frames(48_000);
        let proposal = desk.studio.select(state, &changes).unwrap();
        desk.edit(piano_d4());
        // An approval would now add the D4 to what the proposal shows.
        let behind = CommandError::AuditionNotCurrent {
            proposal,
            base: Revision::new(0),
            current: Revision::new(1),
        };
        assert_eq!(
            desk.studio.audition(proposal, sound, second),
            Err(Refusal::from(behind))
        );
        let approved = desk.publish(proposal).unwrap();
        let consumed = CommandError::ProposalConsumed {
            proposal,
            transaction: approved.transaction(),
        };
        assert_eq!(
            desk.studio.audition(proposal, sound, second),
            Err(Refusal::from(consumed))
        );

        let other = desk.start(every_right(), LIMITS);
        let (state, changes) = desk.open(other, vec![g1_to(3)]);
        let proposal = desk.studio.select(state, &changes).unwrap();
        desk.submit(Action::Discard { proposal }).unwrap();
        assert_eq!(
            desk.studio.audition(proposal, sound, second),
            Err(Refusal::from(CommandError::ProposalDiscarded(proposal)))
        );
    }

    #[test]
    fn a_private_render_hears_the_whole_version() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (on, _) = desk.open(key, vec![g1_to(2)]);
        let commands = vec![add(MockDevice::Drive)];
        let (state, _) = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        desk.edit(piano_d4());
        let job = desk.render(key, state, 48_000).unwrap();
        let ticket = desk.ticket(job);
        let heard = ticket.music();
        assert_eq!((midi(heard, G1), midi(heard, PIANO_C4)), (66, 60));
        assert_eq!(ticket.sound().units()[0].device, MockDevice::Drive);
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(caller.job(key, job), Ok(JobState::Running));
        desk.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        assert_eq!(
            desk.studio.deliver(&ticket, Delivery::Failed),
            Err(Refusal::JobOver(job))
        );
        let mut caller = desk.studio.caller(AGENT);
        assert_eq!(caller.job(key, job), Ok(JobState::Finished));
    }

    #[test]
    fn a_review_by_ear_needs_a_finished_audition_of_this_proposal() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (state, changes) = desk.open(key, vec![g1_to(2), bass_c2()]);
        let whole = desk.studio.select(state, &changes).unwrap();
        let guitar = desk.studio.select(state, &changes[..1]).unwrap();
        let sound = desk.studio.sound();
        let unheard = |proposal| Err(Refusal::Unheard(proposal));
        let by_ear = Evidence::Audition;
        assert_eq!(desk.studio.review(guitar, by_ear), unheard(guitar));

        // A render of the version or of the whole of it is another sound.
        let job = desk.render(key, state, 48_000).unwrap();
        let ticket = desk.ticket(job);
        desk.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        hear(&mut desk, whole, sound);
        assert_eq!(desk.studio.review(guitar, by_ear), unheard(guitar));
        // So is an audition that failed, or one with another sound.
        let job = desk.studio.audition(guitar, sound, frames(1)).unwrap();
        assert_eq!(desk.studio.review(guitar, by_ear), unheard(guitar));
        let ticket = desk.ticket(job);
        desk.studio.deliver(&ticket, Delivery::Failed).unwrap();
        assert_eq!(desk.studio.review(guitar, by_ear), unheard(guitar));
        let on = state;
        let commands = vec![add(MockDevice::Drive)];
        let (state, sounds) = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        let driven = desk.studio.select_sound(state, &sounds).unwrap();
        hear(&mut desk, guitar, driven);
        assert_eq!(desk.studio.review(guitar, by_ear), unheard(guitar));

        hear(&mut desk, guitar, sound);
        let review = desk.studio.review(guitar, by_ear).unwrap();
        let proposal = guitar;
        desk.submit(Action::Approve { proposal, review }).unwrap();
        assert_eq!(midi(desk.project(), G1), 66);
        assert!(bass_line(desk.project()).is_empty());
    }

    #[test]
    fn a_new_sound_makes_a_review_by_ear_stale_but_not_one_of_the_score() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (state, changes) = desk.open(key, vec![g1_to(2)]);
        let proposal = desk.studio.select(state, &changes).unwrap();
        let on_paper = desk.studio.select(state, &changes).unwrap();
        let read = desk.review(on_paper);
        let sound = desk.studio.sound();
        hear(&mut desk, proposal, sound);
        let heard = desk.studio.review(proposal, Evidence::Audition).unwrap();

        // The same devices again are still a new sound.
        let same = desk.studio.rack(sound).unwrap().clone();
        let changed = desk.studio.set_sound(same);
        assert_ne!(changed, sound);
        let before = desk.state();
        let review = heard;
        assert_eq!(
            desk.submit(Action::Approve { proposal, review }),
            Err(CommandError::AuditionStale(heard))
        );
        assert_eq!(
            desk.studio.review(proposal, Evidence::Audition),
            Err(Refusal::Unheard(proposal))
        );
        assert_eq!(desk.state(), before);
        // The review of the score never spoke of the sound.
        let (proposal, review) = (on_paper, read);
        desk.submit(Action::Approve { proposal, review }).unwrap();
        assert_eq!(midi(desk.project(), G1), 66);
    }

    #[test]
    fn a_manual_edit_makes_a_review_by_ear_stale() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (state, changes) = desk.open(key, vec![g1_to(2)]);
        let proposal = desk.studio.select(state, &changes).unwrap();
        let sound = desk.studio.sound();
        hear(&mut desk, proposal, sound);
        let review = desk.studio.review(proposal, Evidence::Audition).unwrap();
        desk.edit(piano_d4());
        assert_eq!(
            desk.submit(Action::Approve { proposal, review }),
            Err(CommandError::AuditionStale(review))
        );
        // A new selection plays the D4, so it can be heard and approved.
        let proposal = desk.studio.select(state, &changes).unwrap();
        hear(&mut desk, proposal, sound);
        let review = desk.studio.review(proposal, Evidence::Audition).unwrap();
        desk.submit(Action::Approve { proposal, review }).unwrap();
        let project = desk.project();
        assert_eq!((midi(project, G1), midi(project, PIANO_C4)), (66, 62));
    }

    #[test]
    fn sound_changes_belong_to_the_sound_they_were_made_on() {
        let mut desk = Desk::new();
        let key = desk.start(every_right(), LIMITS);
        let (on, _) = desk.open(key, vec![]);
        let commands = vec![add(MockDevice::Drive)];
        let (state, changes) = tuned(desk.ask(key, RunAction::Tune { on, commands }));
        desk.studio.set_sound(rack(&[add(MockDevice::Drive)]));
        assert_eq!(
            desk.studio.select_sound(state, &changes),
            Err(Refusal::Sound(MockError::SoundChanged))
        );
    }

    #[test]
    fn the_musician_can_still_review_their_own_proposal_by_ear() {
        let mut desk = Desk::new();
        let request = desk.request(Action::Propose {
            commands: vec![g1_to(2)],
            playability: Playability::Report,
        });
        let receipt = desk.studio.submit(request).unwrap();
        let Outcome::Proposed { proposal } = receipt.outcome else {
            panic!("expected a proposal, got {receipt:?}");
        };
        // No run made it, so there is nothing for a run to render.
        let sound = desk.studio.sound();
        assert_eq!(
            desk.studio.audition(proposal, sound, frames(1)),
            Err(Refusal::UnknownRun)
        );
        desk.studio.review(proposal, Evidence::Audition).unwrap();
    }
}
