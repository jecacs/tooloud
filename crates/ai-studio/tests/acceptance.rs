//! What a musician can rely on while an agent works on the open project.
//!
//! The tests know the studio only from outside. Every pitch, frame, count and
//! revision is worked out by hand, and the music a test expects is built note
//! by note instead of by the commands under test.

use std::collections::HashSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use librecompose_ai_studio::{
    CallerId, Delivery, JobState, Limits, MockChangeId, MockCommand, MockDevice, MockError,
    MockRack, Percent, Permissions, Refusal, RenderTicket, Reply, Resource, Right, RunAction,
    RunKey, RunState, Studio, Task, VersionState,
};
use librecompose_project_core::{
    Action, Alteration, Anchor, Capo, ChangeId, Clip, ClipId, Command, CommandError, CommandResult,
    CommandService, CopyScope, Dependency, Diagnostic, ElapsedTime, Event, EventId, EventRef,
    Evidence, Fingering, Fret, FrettedInstrument, InstrumentAssignment, KeyChange, KeySignature,
    LocalOffset, Measure, MeasureId, MeasurePosition, Media, Note, NoteId, NoteInput, NoteRef,
    NoteValue, Occurrence, OperationId, OrdinaryLength, Outcome, Part, PartId, PerformancePosition,
    Playability, Project, ProjectId, ProposalId, Rational, Receipt, Rejection, Request,
    RetunePolicy, ReviewId, Revision, SampleRate, Score, SessionId, Source, SourceFrame, SourceId,
    SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber, Target, TempoChange, TempoMap,
    TempoMark, Tie, TimeSignature, Timeline, Track, TrackId, TransactionId, Tuning, View, Voice,
    VoiceNumber, VoiceSlot, VoiceView, WorkError, WorkScope, WorkVersion, WrittenValue,
};

/// The revision the session opens at.
const R: u64 = 2;

const AGENT: CallerId = CallerId::new(0xA6E7);

/// Three iterations, twelve commands, one job at a time, 30 seconds and two
/// seconds of sound at 48 kHz.
const PLAN: Limits = Limits {
    duration: Duration::from_secs(30),
    iterations: 3,
    commands: 12,
    jobs: 1,
    frames: 96_000,
};

/// Limits that do not get in the way of a test about something else.
const ROOMY: Limits = Limits {
    duration: Duration::from_secs(3_600),
    iterations: 1_000,
    commands: 1_000,
    jobs: 10,
    frames: 1_000_000,
};

// The passage, written down.

/// Defines the small values of the passage, one line each.
macro_rules! define {
    ($($name:ident($($arg:ident: $of:ty),*) -> $kind:ty = $value:expr;)*) => {
        $(fn $name($($arg: $of),*) -> $kind {
            $value
        })*
    };
}

define! {
    project_id() -> ProjectId = ProjectId::new(0x7001).unwrap();
    earlier_session() -> SessionId = SessionId::new(0x6001).unwrap();
    session() -> SessionId = SessionId::new(0x6002).unwrap();
    operation(number: u128) -> OperationId = OperationId::new(number).unwrap();

    guitar() -> PartId = PartId::new(0x2001).unwrap();
    piano() -> PartId = PartId::new(0x2002).unwrap();
    bass() -> PartId = PartId::new(0x2003).unwrap();
    first_voice() -> VoiceNumber = VoiceNumber::new(1).unwrap();
    voice(staff: u128) -> VoiceSlot = VoiceSlot::new(StaffId::new(staff).unwrap(), first_voice());
    guitar_voice() -> VoiceSlot = voice(0x3001);
    right_hand() -> VoiceSlot = voice(0x3002);
    left_hand() -> VoiceSlot = voice(0x3003);
    bass_voice() -> VoiceSlot = voice(0x3004);
    note(id: u128) -> NoteId = NoteId::new(id).unwrap();
    g1() -> NoteId = note(0x5001);
    c4() -> NoteId = note(0x5002);

    whole(number: i64) -> Rational = Rational::new(number, 1).unwrap();
    offset(beat: i64) -> LocalOffset = LocalOffset::new(whole(beat)).unwrap();
    bar(number: u128) -> MeasureId = MeasureId::new(0x1000 + number).unwrap();
    // A beat of a bar, counted from 0.
    at(number: u128, beat: i64) -> MeasurePosition = MeasurePosition::new(bar(number), offset(beat));
    quarter() -> WrittenValue = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    g_major() -> KeySignature = KeySignature::new(1).unwrap();

    natural() -> Alteration = Alteration::Natural;
    pitch(step: Step, octave: i8) -> SpelledPitch = SpelledPitch::new(step, natural(), octave).unwrap();
    sharp() -> Alteration = Alteration::Sharp;
    f_sharp(octave: i8) -> SpelledPitch = SpelledPitch::new(Step::F, sharp(), octave).unwrap();
    string(number: u8) -> StringNumber = StringNumber::new(number).unwrap();
    stop(on: u8, fret: u8) -> Fingering = Fingering::new(string(on), Fret::new(fret));

    track() -> TrackId = TrackId::new(0x8001).unwrap();
    private_track() -> TrackId = TrackId::new(0x8002).unwrap();
    frame(number: u64) -> SourceFrame = SourceFrame::new(number);
    from_start(end: u64) -> SourceRange = SourceRange::new(frame(0), frame(end)).unwrap();
    frames(count: u64) -> NonZeroU64 = NonZeroU64::new(count).unwrap();
}

/// A quarter note, or a chord of that length.
fn event(id: EventId, position: MeasurePosition, notes: Vec<Note>) -> Event {
    Event::chord(id, position, quarter(), notes).unwrap()
}

/// The music of one voice in one bar, as a fact that work can read.
fn cell(voice: VoiceSlot, number: u128) -> Dependency {
    let measure = bar(number);
    Dependency::Cell { voice, measure }
}

/// Eight bars of 4/4 in G major, at 120 quarter notes per minute and at 96
/// from bar 5.
///
/// The guitar starts bar 1 with `g1` on its open first string. The piano
/// answers in bar 2 with C4 and E4 over C3. The bass part is empty. A take is
/// fixed at 8 seconds, and a loop hangs on the downbeat of bar 5. Both are the
/// same moment as long as the tempo stays. A second track holds a private memo
/// at 10 seconds.
struct Passage {
    g1: Note,
    answer: SpelledPitch,
    bass: Vec<Event>,
    ties: Vec<Tie>,
    form: Vec<u128>,
}

impl Passage {
    fn new() -> Self {
        Self {
            g1: Note::fretted(g1(), pitch(Step::E, 4), stop(1, 0)),
            answer: pitch(Step::C, 4),
            bass: vec![],
            ties: vec![],
            form: (1..=8).collect(),
        }
    }

    /// The passage with `g1` at fret 2, which sounds F♯4.
    fn with_fret_two() -> Self {
        let mut passage = Self::new();
        passage.g1 = Note::fretted(g1(), f_sharp(4), stop(1, 2));
        passage
    }

    /// The same with D4 in place of the piano's C4.
    fn and_d4(mut self) -> Self {
        self.answer = pitch(Step::D, 4);
        self
    }

    fn and_bass(mut self, bass: Vec<Event>) -> Self {
        self.bass = bass;
        self
    }

    fn project(self) -> Project {
        let quarters = |count| PerformancePosition::new(whole(count));
        let tempo = |at, speed| TempoChange::new(at, TempoMark::quarter(whole(speed)).unwrap());
        let tempo = TempoMap::new([tempo(quarters(0), 120), tempo(quarters(16), 96)]).unwrap();
        let bars =
            (1..=8).map(|n| Measure::with_time_signature(bar(n), TimeSignature::COMMON_TIME));
        let grid = Timeline::new(bars).unwrap().with_tempo(tempo);
        let timeline = grid.with_form(self.form.into_iter().map(bar)).unwrap();

        let staff = |slot: VoiceSlot, events: Vec<Event>| {
            let voice = Voice::new(slot.voice(), events).unwrap();
            let staff = Staff::new(slot.staff(), [voice]).unwrap();
            let key = KeyChange::new(bar(1), g_major());
            staff.with_key_changes([key]).unwrap()
        };
        let id = |value| EventId::new(value).unwrap();
        let riff = event(id(0x4001), at(1, 0), vec![self.g1]);
        let c4 = Note::pitched(c4(), self.answer);
        let e4 = Note::pitched(note(0x5003), pitch(Step::E, 4));
        let c3 = Note::pitched(note(0x5004), pitch(Step::C, 3));
        let above = event(id(0x4002), at(2, 0), vec![c4, e4]);
        let below = event(id(0x4003), at(2, 0), vec![c3]);
        let hands = [
            staff(right_hand(), vec![above]),
            staff(left_hand(), vec![below]),
        ];
        let neck = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let low_neck = InstrumentAssignment::standard_bass(Capo::NONE).unwrap();
        let parts = [
            Part::new(guitar(), neck, [staff(guitar_voice(), vec![riff])]).unwrap(),
            Part::new(piano(), InstrumentAssignment::piano(), hands).unwrap(),
            Part::new(bass(), low_neck, [staff(bass_voice(), self.bass)]).unwrap(),
        ];
        let score = Score::new(parts).unwrap().with_ties(self.ties).unwrap();

        let source = |value, hertz, frames| {
            let rate = SampleRate::new(hertz).unwrap();
            Source::new(SourceId::new(value).unwrap(), rate, frames).unwrap()
        };
        let clip = |value, source, end, anchor| {
            let source = SourceId::new(source).unwrap();
            Clip::new(ClipId::new(value).unwrap(), source, from_start(end), anchor)
        };
        let after = |seconds| Anchor::Elapsed(ElapsedTime::from_seconds(whole(seconds)));
        let take = clip(0x8101, 0x9001, 96_000, after(8));
        let beat = clip(0x8102, 0x9002, 88_200, Anchor::Beat(quarters(16)));
        let memo = clip(0x8103, 0x9003, 48_000, after(10));
        let sources = [
            source(0x9001, 48_000, 480_000),
            source(0x9002, 44_100, 88_200),
            source(0x9003, 48_000, 48_000),
        ];
        let shared = Track::new(track(), [take, beat]).unwrap();
        let private = Track::new(private_track(), [memo]).unwrap();
        let media = Media::new(sources, [shared, private]).unwrap();
        Project::with_media(project_id(), timeline, Some(score), media).unwrap()
    }
}

// Commands and requests.

/// Moves a note to another place on the neck.
fn refret(note: NoteId, string: u8, fret: u8) -> Command {
    Command::ChangeFret {
        note,
        fingering: stop(string, fret),
        key: g_major(),
    }
}

fn fretted(string: u8, fret: u8) -> NoteInput {
    let (fingering, key) = (stop(string, fret), g_major());
    NoteInput::Fret { fingering, key }
}

/// Adds a quarter note.
fn insert(voice: VoiceSlot, position: MeasurePosition, input: NoteInput) -> Command {
    Command::InsertNote {
        voice,
        position,
        value: quarter(),
        input,
    }
}

define! {
    // Moves `g1` along the first string.
    fret(fret: u8) -> Command = refret(g1(), 1, fret);
    // C2 at the start of bar 3: string 3 is A1, MIDI 33, and fret 3 raises it
    // to 36.
    bass_c2() -> Command = insert(bass_voice(), at(3, 0), fretted(3, 3));
    // The open first string of the bass.
    bass_g2(number: u128, beat: i64) -> Command = insert(bass_voice(), at(number, beat), fretted(1, 0));
}

/// Raises the piano's C4 to D4.
fn answer_with_d4() -> Command {
    Command::ChangeWrittenPitch {
        note: c4(),
        written: pitch(Step::D, 4),
        string: None,
    }
}

fn chord_tone(event: EventRef, input: NoteInput) -> Command {
    Command::AddChordTone { event, input }
}

/// Ties the notes of the first two commands of a batch.
fn tie() -> Command {
    let (from, to) = (NoteRef::Inserted(0), NoteRef::Inserted(1));
    Command::AddTie { from, to }
}

fn add_clip(track: TrackId, source: u128, link: Option<Occurrence>) -> Command {
    Command::AddClip {
        track,
        source: SourceId::new(source).unwrap(),
        range: from_start(10),
        anchor: Anchor::Beat(PerformancePosition::ORIGIN),
        link,
    }
}

/// Gives a part a mock drive.
fn add_drive(part: PartId) -> MockCommand {
    let device = MockDevice::Drive;
    MockCommand::Add { part, device }
}

fn edit(commands: impl Into<Vec<Command>>) -> Action {
    Action::Edit {
        commands: commands.into(),
        playability: Playability::Report,
    }
}

fn open(commands: impl Into<Vec<Command>>) -> RunAction {
    RunAction::Open {
        playability: Playability::Report,
        commands: commands.into(),
    }
}

fn stage(on: VersionState, commands: impl Into<Vec<Command>>) -> RunAction {
    let commands = commands.into();
    RunAction::Stage { on, commands }
}

fn tune(on: VersionState, commands: impl Into<Vec<MockCommand>>) -> RunAction {
    let commands = commands.into();
    RunAction::Tune { on, commands }
}

fn propose(from: VersionState, changes: &[ChangeId]) -> RunAction {
    let changes = changes.to_vec();
    RunAction::Propose { from, changes }
}

fn render(of: VersionState, count: u64) -> RunAction {
    let frames = frames(count);
    RunAction::Render { of, frames }
}

// Rights.

fn measures(part: PartId, bars: impl IntoIterator<Item = u128>) -> Target {
    let measures = bars.into_iter().map(bar).collect();
    Target::Measures { part, measures }
}

/// Reads and edits music, and has no other right.
fn split(read: impl Into<Vec<Target>>, edit: impl Into<Vec<Target>>) -> Permissions {
    let (read, edit) = (read.into(), edit.into());
    Permissions {
        music: WorkScope { read, edit },
        ..Permissions::default()
    }
}

fn music(targets: impl Into<Vec<Target>>) -> Permissions {
    let targets = targets.into();
    split(targets.clone(), targets)
}

/// Every right on the notes of all three parts.
fn everything() -> Permissions {
    let parts = [guitar(), piano(), bass()];
    Permissions {
        tune: vec![guitar(), bass()],
        propose: true,
        render: true,
        ..music(parts.map(|part| measures(part, 1..=8)))
    }
}

/// The answer to a batch that names something outside the grant.
fn out_of_scope<T>(command: usize) -> Result<T, Refusal> {
    Err(WorkError::OutOfScope { command }.into())
}

// The room: the musician's side, the agent's door and a clock on the wall.

struct Room {
    studio: Studio,
    session: SessionId,
    /// Nanoseconds since the clock was set.
    clock: Arc<AtomicU64>,
    /// How many operations the musician has asked for.
    asked: u128,
}

/// All that Undo, Redo and a reader of the main project can tell.
type Desk = (Project, Revision, Vec<TransactionId>, Vec<TransactionId>);

/// A version after a batch, and what the batch changed.
type Staged<Change> = (VersionState, Vec<Change>);

impl Room {
    fn new() -> Self {
        Self::with(Passage::new())
    }

    /// Opens the passage as an earlier session left it. That session entered a
    /// note and took it back, so this one starts at revision 2 and has no
    /// history of its own.
    fn with(passage: Passage) -> Self {
        let mut earlier = Self::enter(passage.project(), earlier_session());
        earlier.play(bass_g2(8, 0));
        earlier.act(Action::Undo).unwrap();
        Self::enter(earlier.main().clone(), session())
    }

    fn enter(project: Project, session: SessionId) -> Self {
        let clock = Arc::new(AtomicU64::new(5_000_000_000));
        let wall = Arc::clone(&clock);
        let read = move || Duration::from_nanos(wall.load(Ordering::Relaxed));
        Self {
            studio: Studio::new(CommandService::open(project, session), read),
            session,
            clock,
            asked: 0,
        }
    }

    /// A room where the agent has every right and has staged a batch.
    fn with_work(commands: impl Into<Vec<Command>>) -> (Self, RunKey, VersionState, Vec<ChangeId>) {
        let mut room = Self::new();
        let key = room.start(everything(), ROOMY);
        let (state, changes) = room.staged(key, 1, open(commands));
        (room, key, state, changes)
    }

    fn wait(&self, time: Duration) {
        let time = u64::try_from(time.as_nanos()).unwrap();
        self.clock.fetch_add(time, Ordering::Relaxed);
    }

    fn main(&self) -> &Project {
        self.studio.service().snapshot()
    }

    fn desk(&self) -> Desk {
        let service = self.studio.service();
        let undo = service.undo_stack().collect();
        let redo = service.redo_stack().collect();
        (self.main().clone(), service.revision(), undo, redo)
    }

    /// A new request of the musician on the current revision.
    fn request(&mut self, action: Action) -> Request {
        self.asked += 1;
        Request {
            project: project_id(),
            session: self.session,
            expected: self.studio.service().revision(),
            operation: operation(self.asked),
            action,
        }
    }

    fn act(&mut self, action: Action) -> Result<Receipt, CommandError> {
        let request = self.request(action);
        self.studio.submit(request)
    }

    /// A manual edit, which must succeed.
    fn play(&mut self, command: Command) -> TransactionId {
        self.act(edit([command])).unwrap().transaction().unwrap()
    }

    /// Leaves one step to undo and one to redo, so that a lost or cleared stack
    /// shows, and returns the desk.
    fn with_history(&mut self) -> Desk {
        let kept = self.play(answer_with_d4());
        let taken = self.play(bass_g2(8, 0));
        self.act(Action::Undo).unwrap();
        let desk = self.desk();
        assert_eq!((&desk.2, &desk.3), (&vec![kept], &vec![taken]));
        desk
    }

    fn start(&mut self, permissions: Permissions, limits: Limits) -> RunKey {
        self.start_for(AGENT, permissions, limits)
    }

    fn start_for(&mut self, caller: CallerId, permissions: Permissions, limits: Limits) -> RunKey {
        let task = Task {
            caller,
            permissions,
            limits,
        };
        self.studio.start(&task).unwrap()
    }

    fn ask(&mut self, key: RunKey, number: u128, action: RunAction) -> Result<Reply, Refusal> {
        let mut caller = self.studio.caller(AGENT);
        caller.submit(key, operation(number), action)
    }

    /// What the agent sees of a version, or of the base.
    fn seen(&mut self, key: RunKey, state: Option<VersionState>) -> Result<View, Refusal> {
        let version = state.map(|state| state.version);
        self.studio.caller(AGENT).read(key, version)
    }

    /// Asks for a batch that must be staged.
    fn staged(&mut self, key: RunKey, number: u128, action: RunAction) -> Staged<ChangeId> {
        let reply = self.ask(key, number, action);
        let Ok(Reply::Staged { state, changes }) = reply else {
            panic!("the batch must be staged, not {reply:?}");
        };
        (state, changes.iter().map(|change| change.id).collect())
    }

    /// Adds a drive to the guitar in the mock sound of a version.
    fn with_drive(&mut self, key: RunKey, number: u128, on: VersionState) -> Staged<MockChangeId> {
        let reply = self.ask(key, number, tune(on, [add_drive(guitar())]));
        let Ok(Reply::Tuned { state, changes }) = reply else {
            panic!("the sound must change, not {reply:?}");
        };
        (state, changes)
    }

    /// Starts a render and hands its ticket to a worker.
    fn dispatch(
        &mut self,
        key: RunKey,
        number: u128,
        of: VersionState,
        count: u64,
    ) -> RenderTicket {
        let reply = self.ask(key, number, render(of, count));
        let Ok(Reply::Rendering { job }) = reply else {
            panic!("a render must start, not {reply:?}");
        };
        self.studio.ticket(job).unwrap()
    }

    fn work(&self, state: VersionState) -> &WorkVersion {
        self.studio.service().work(state.version).unwrap()
    }

    /// The event and the note that a change of a version inserted.
    fn added(&self, state: VersionState, change: usize) -> (EventId, NoteId) {
        inserted(self.work(state).changes()[change].results())
    }

    /// Selects changes and reviews the result in the score.
    fn reviewed(&mut self, state: VersionState, changes: &[ChangeId]) -> (ProposalId, ReviewId) {
        let proposal = self.studio.select(state, changes).unwrap();
        (proposal, self.read(proposal))
    }

    fn read(&mut self, proposal: ProposalId) -> ReviewId {
        self.studio.review(proposal, Evidence::ScoreOnly).unwrap()
    }

    fn approve(&mut self, proposal: ProposalId, review: ReviewId) -> Result<Receipt, CommandError> {
        self.act(Action::Approve { proposal, review })
    }
}

/// The new event and note of the first command.
fn inserted(results: &[CommandResult]) -> (EventId, NoteId) {
    match results[0] {
        CommandResult::NoteInserted { event, note }
        | CommandResult::ChordToneAdded { event, note } => (event, note),
        ref other => panic!("a note is added, not {other:?}"),
    }
}

/// The same for an edit or an approval that was published.
fn published(receipt: &Receipt) -> (EventId, NoteId) {
    match &receipt.outcome {
        Outcome::Edited { results, .. } => inserted(results),
        other => panic!("music is published, not {other:?}"),
    }
}

/// The refusal of a selection or an approval that writes outside the grant.
fn beyond(room: &Room, state: VersionState, dependency: Dependency) -> Refusal {
    let grant = room.work(state).grant();
    CommandError::OutOfScope { grant, dependency }.into()
}

mod walkthrough {
    use super::*;

    /// A note as written, as heard, as a MIDI number and on the neck.
    fn shown(project: &Project, note: NoteId) -> (SpelledPitch, SpelledPitch, u8, Fingering) {
        let note = project.describe_note(note).unwrap();
        let (written, sounding) = (note.written().unwrap(), note.sounding().unwrap());
        (
            written,
            sounding,
            note.midi().unwrap(),
            note.fingering().unwrap(),
        )
    }

    /// The output frame at 48 kHz where each entry of the passage starts.
    fn starts(project: &Project) -> Vec<i64> {
        let playback = project.playback(SampleRate::new(48_000).unwrap()).unwrap();
        assert!(playback.unplaced().is_empty());
        let events = playback.events().iter();
        events.map(|entry| entry.start().get()).collect()
    }

    #[test]
    fn the_musician_keeps_one_change_of_two_alternatives() {
        let desk = |music: &Project, revision, undo: &[_], redo: &[_]| {
            let revision = Revision::new(revision);
            (music.clone(), revision, undo.to_vec(), redo.to_vec())
        };
        // Open the passage.
        let mut room = Room::new();
        let base = Passage::new().project();
        assert_eq!(room.desk(), desk(&base, R, &[], &[]));
        let open_string = (pitch(Step::E, 5), pitch(Step::E, 4), 64, stop(1, 0));
        assert_eq!(shown(room.main(), g1()), open_string);
        let midi = |id| room.main().describe_note(note(id)).unwrap().midi();
        assert_eq!([0x5002, 0x5003, 0x5004].map(midi), [60, 64, 48].map(Some));
        let grid = base.timeline();
        let downbeat = |number| grid.occurrences_of(bar(number)).next().unwrap().1;
        let frame = |at| grid.tempo().frame(at, SampleRate::new(48_000).unwrap());
        let frames = [downbeat(5), downbeat(6), grid.end()].map(|at| frame(at).unwrap().get());
        assert_eq!(frames, [384_000, 504_000, 864_000]);
        // g1, the answer in bar 2, the take, the loop and the memo.
        let reference = [0, 96_000, 96_000, 96_000, 384_000, 384_000, 480_000];
        assert_eq!(starts(room.main()), reference);

        // The agent tries two alternatives on the same base.
        let rights = music([measures(guitar(), [1]), measures(bass(), [3])]);
        let key = room.start(rights, PLAN);
        let (a, in_a) = room.staged(key, 1, open([fret(2), bass_c2()]));
        let (b, in_b) = room.staged(key, 2, open([fret(3)]));
        assert_eq!((in_a.len(), in_b.len()), (2, 1));
        let at_two = (f_sharp(5), f_sharp(4), 66, stop(1, 2));
        assert_eq!(shown(room.work(a).candidate(), g1()), at_two);
        let at_three = (pitch(Step::G, 5), pitch(Step::G, 4), 67, stop(1, 3));
        assert_eq!(shown(room.work(b).candidate(), g1()), at_three);
        // Bass is written an octave above its sound.
        let low = (pitch(Step::C, 3), pitch(Step::C, 2), 36, stop(3, 3));
        let (_, c2) = room.added(a, 1);
        assert_eq!(shown(room.work(a).candidate(), c2), low);
        assert_eq!(starts(room.work(a).candidate())[4], 192_000);
        assert_eq!(room.desk(), desk(&base, R, &[], &[]));

        // The musician raises the piano's C4 to D4.
        let manual = room.play(answer_with_d4());
        let with_d4 = Passage::new().and_d4().project();
        assert_eq!(room.desk(), desk(&with_d4, R + 1, &[manual], &[]));
        assert_eq!([a, b].map(|state| room.work(state).base()), [&base, &base]);

        // The musician picks the guitar edit of A alone, and has B at hand.
        let (chosen, review) = room.reviewed(a, &in_a[..1]);
        let (rival, review_b) = room.reviewed(b, &in_b);
        let expected = Passage::with_fret_two().and_d4().project();
        let proposal = room.studio.service().proposal(chosen).unwrap();
        assert_eq!(proposal.candidate(), Some(&expected));
        assert_eq!(proposal.selection().unwrap().changes, in_a[..1]);
        let [change] = proposal.notes() else {
            panic!("exactly one note changes");
        };
        let [before, after] = [&change.before, &change.after].map(|note| note.as_ref().unwrap());
        assert_eq!((before.note, before.midi()), (g1(), Some(64)));
        assert_eq!((after.note, after.midi()), (g1(), Some(66)));
        assert_eq!(room.desk(), desk(&with_d4, R + 1, &[manual], &[]));

        // The reply to the approval is lost, and the same request goes again.
        let (proposal, other) = (chosen, rival);
        let approval = room.request(Action::Approve { proposal, review });
        let receipt = room.studio.submit(approval.clone()).unwrap();
        let published = receipt.transaction().unwrap();
        let accepted = desk(&expected, R + 2, &[manual, published], &[]);
        assert_eq!(room.desk(), accepted);
        assert_eq!(room.studio.submit(approval.clone()), Ok(receipt.clone()));
        assert_eq!(room.desk(), accepted);
        // No clip moved, and there is no bass note.
        assert_eq!(starts(room.main()), reference);

        // What was used stays used, and B came too late.
        let transaction = Some(published);
        let consumed = CommandError::ProposalConsumed {
            proposal,
            transaction,
        };
        assert_eq!(room.approve(chosen, review), Err(consumed));
        let changed = vec![cell(guitar_voice(), 1)];
        let too_late = Err(CommandError::StaleProposal {
            proposal: other,
            changed: changed.clone(),
        });
        assert_eq!(room.approve(other, review_b), too_late);
        let mut altered = approval.clone();
        altered.action = Action::Discard { proposal: other };
        let conflict = Err(CommandError::OperationConflict(approval.operation));
        assert_eq!(room.studio.submit(altered), conflict);
        assert_eq!(room.desk(), accepted);

        // Undo names the approved transaction.
        room.act(Action::UndoTransaction(published)).unwrap();
        let undone = desk(&with_d4, R + 3, &[manual], &[published]);
        assert_eq!(room.desk(), undone);
        assert_eq!(room.approve(other, review_b), too_late);
        assert_eq!(room.studio.submit(approval), Ok(receipt));
        assert_eq!(room.desk(), undone);

        room.act(Action::Redo).unwrap();
        let redone = desk(&expected, R + 4, &[manual, published], &[]);
        assert_eq!(room.desk(), redone);
        assert_eq!(room.approve(other, review_b), too_late);
        let work = b.version;
        let closed = WorkError::BaseChanged { work, changed };
        assert_eq!(room.studio.select(b, &in_b), Err(closed.into()));
    }
}

mod isolation {
    use super::*;

    #[test]
    fn nothing_but_an_approval_moves_the_project() {
        let mut room = Room::new();
        let desk = room.with_history();
        // Everything a caller can ask for, also with a failure.
        let key = room.start(everything(), ROOMY);
        let (state, changes) = room.staged(key, 1, open([fret(2), bass_c2()]));
        let too_long = stage(state, [fret(3), bass_g2(3, 4)]);
        room.ask(key, 2, too_long).unwrap_err();
        let (state, drive) = room.with_drive(key, 3, state);
        let offer = room.ask(key, 4, propose(state, &changes));
        let Ok(Reply::Proposed { proposal }) = offer else {
            panic!("both changes are offered, not {offer:?}");
        };
        let ticket = room.dispatch(key, 5, state, 1);
        room.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        // Everything the musician can do short of an approval.
        let (chosen, _) = room.reviewed(state, &changes[..1]);
        let tried = room.studio.select_sound(state, &drive).unwrap();
        room.studio.audition(chosen, tried, frames(1)).unwrap();
        room.studio.set_sound(MockRack::default());
        room.act(Action::Discard { proposal }).unwrap();
        let withdrawn = Err(CommandError::ProposalDiscarded(proposal).into());
        let look = room.studio.review(proposal, Evidence::ScoreOnly);
        assert_eq!(look, withdrawn);
        room.studio.narrow(key.run, &everything()).unwrap();
        room.studio.cancel(key.run).unwrap();
        // A revision never comes back, so this holds for every step above.
        assert_eq!(room.desk(), desk);
    }

    #[test]
    fn a_stage_sees_the_one_before_and_a_failed_batch_leaves_no_trace() {
        let mut room = Room::new();
        let desk = room.with_history();
        let key = room.start(music([measures(bass(), [3])]), ROOMY);
        let (first, _) = room.staged(key, 1, open([bass_c2()]));
        let (id, low) = room.added(first, 0);
        // The second stage moves the new note and adds one on the same string:
        // A1 raised by 5 and by 7 gives D2 and E2.
        let above = chord_tone(EventRef::Existing(id), fretted(3, 7));
        let batch = [refret(low, 3, 5), above];
        let (second, _) = room.staged(key, 2, stage(first, batch));
        let (_, high) = room.added(second, 2);
        let d2 = Note::fretted(low, pitch(Step::D, 2), stop(3, 5));
        let e2 = Note::fretted(high, pitch(Step::E, 2), stop(3, 7));
        let bass = vec![event(id, at(3, 0), vec![d2, e2])];
        let expected = Passage::new().and_d4().and_bass(bass.clone()).project();
        let (note, other) = (high, low);
        let conflict = Diagnostic::StringConflict { note, other };
        let trace = |room: &mut Room| {
            let work = room.work(second);
            assert_eq!(work.candidate(), &expected);
            assert!(work.candidate().diagnostics().contains(&conflict));
            assert_eq!((work.revision().get(), work.changes().len()), (2, 3));
            assert_eq!(room.desk(), desk);
            let status = room.studio.status(key.run).unwrap();
            assert_eq!(status.versions, [second]);
            let seen = room.seen(key, Some(second)).unwrap();
            assert_eq!(seen.music[0].events, bass);
            seen
        };
        let seen = trace(&mut room);

        // Another string would end the conflict. The next command fails, and
        // takes the good one along.
        let away = refret(high, 2, 2);
        let batch = [away.clone(), bass_g2(3, 4)];
        let failed = room.ask(key, 3, stage(second, batch));
        let reason = Rejection::MeasureOverflow {
            position: at(3, 4),
            end: offset(5),
            measure_length: OrdinaryLength::new(whole(4)).unwrap(),
        };
        let refused = CommandError::Rejected { command: 1, reason };
        assert_eq!(failed, Err(refused.into()));
        assert_eq!(trace(&mut room), seen);

        // The version is as good as before. After the next stage nobody can go
        // on from the state that was, and trying costs nothing.
        let (current, changes) = room.staged(key, 4, stage(second, [away]));
        let status = room.studio.status(key.run);
        let stale = Some(Refusal::Stale { current });
        assert_eq!(room.ask(key, 5, stage(second, [])).err(), stale);
        assert_eq!(room.studio.select(second, &changes).err(), stale);
        assert_eq!(room.studio.status(key.run), status);
    }

    #[test]
    fn an_identity_is_given_once_whatever_becomes_of_its_note() {
        let by_hand = |room: &mut Room, command| published(&room.act(edit([command])).unwrap());
        // Two alternatives and the musician each add a note.
        let begin = || {
            let (mut room, key, a, _) = Room::with_work([bass_c2()]);
            let (b, in_b) = room.staged(key, 2, open([bass_c2()]));
            let manual = by_hand(&mut room, bass_g2(6, 0));
            let ids = vec![room.added(a, 0), room.added(b, 0), manual];
            (room, key, a, (b, in_b), ids)
        };
        // In a session where nothing fails, the next note gets this identity.
        let (mut calm, key, a, ..) = begin();
        let (a, _) = calm.staged(key, 3, stage(a, [bass_g2(3, 1)]));
        let next = calm.added(a, 1);

        // A batch cannot guess it for a note that it only now creates, and the
        // guess runs no command.
        let (mut room, key, a, (b, in_b), mut ids) = begin();
        let guess = chord_tone(EventRef::Existing(next.0), fretted(2, 0));
        let batch = stage(a, [bass_g2(3, 1), guess]);
        assert_eq!(room.ask(key, 3, batch), out_of_scope(1));
        // A batch that runs and fails uses it up.
        let batch = stage(a, [bass_g2(3, 1), bass_g2(3, 4)]);
        room.ask(key, 4, batch).unwrap_err();
        ids.push(next);
        // So do a withdrawn proposal and Undo.
        let proposal = room.studio.select(b, &in_b).unwrap();
        room.act(Action::Discard { proposal }).unwrap();
        room.act(Action::Undo).unwrap();
        let (a, _) = room.staged(key, 5, stage(a, [bass_g2(3, 2)]));
        ids.push(room.added(a, 1));
        ids.push(by_hand(&mut room, bass_g2(6, 0)));

        // An approval publishes the identities that the review showed.
        let first = room.work(a).changes()[0].id();
        let (proposal, review) = room.reviewed(a, &[first]);
        let shown = room.studio.service().proposal(proposal).unwrap();
        assert_eq!(inserted(shown.results()), ids[0]);
        let receipt = room.approve(proposal, review).unwrap();
        assert_eq!(published(&receipt), ids[0]);
        let low = room.main().describe_note(ids[0].1).unwrap();
        assert_eq!((low.event, low.midi()), (ids[0].0, Some(36)));
        room.act(Action::Undo).unwrap();
        ids.push(by_hand(&mut room, bass_c2()));

        let events: HashSet<_> = ids.iter().map(|(event, _)| event).collect();
        let notes: HashSet<_> = ids.iter().map(|(_, note)| note).collect();
        assert_eq!((ids.len(), events.len(), notes.len()), (7, 7, 7));
    }

    #[test]
    fn undo_of_an_approval_never_takes_a_later_edit_along() {
        let (mut room, _, state, changes) = Room::with_work([fret(2)]);
        let (proposal, review) = room.reviewed(state, &changes);
        let receipt = room.approve(proposal, review).unwrap();
        let requested = receipt.transaction().unwrap();
        // The musician goes on elsewhere, and takes the second edit back.
        let later = room.play(answer_with_d4());
        room.play(bass_g2(8, 0));
        room.act(Action::Undo).unwrap();
        let desk = room.desk();
        assert_eq!((&desk.2, desk.3.len()), (&vec![requested, later], 1));

        let head = Some(later);
        let blocked = CommandError::NotHistoryHead { requested, head };
        let undo = room.act(Action::UndoTransaction(requested));
        assert_eq!((undo, room.desk()), (Err(blocked), desk));
    }
}

mod selection {
    use super::*;

    fn missing(change: ChangeId, missing: &[ChangeId]) -> Result<ProposalId, Refusal> {
        let missing = missing.to_vec();
        Err(WorkError::MissingPrerequisites { change, missing }.into())
    }

    #[test]
    fn leaving_a_change_out_never_moves_a_chord_tone_to_another_event() {
        // Three bass notes, and a tone for the chord on the second. The batch
        // names that event by the index of its command.
        let on_beat = |beat, input| insert(bass_voice(), at(3, beat), input);
        let tone = chord_tone(EventRef::Inserted(1), fretted(1, 0));
        let (d2, e2) = (fretted(2, 0), fretted(2, 2));
        let batch = [bass_c2(), on_beat(1, d2), on_beat(2, e2), tone];
        let (mut room, key, state, changes) = Room::with_work(batch);
        let [second, third, tone] = [1, 2, 3].map(|index| changes[index]);
        let without = room.studio.select(state, &[third, tone]);
        assert_eq!(without, missing(tone, &[second]));

        // Without the first note every index is off by one.
        let proposal = room.studio.select(state, &[tone, third, second]);
        let ids = [1, 2, 3].map(|index| room.added(state, index));
        let d2 = Note::fretted(ids[0].1, pitch(Step::D, 2), stop(2, 0));
        let e2 = Note::fretted(ids[1].1, pitch(Step::E, 2), stop(2, 2));
        let g2 = Note::fretted(ids[2].1, pitch(Step::G, 2), stop(1, 0));
        let chord = event(ids[0].0, at(3, 1), vec![d2, g2]);
        let single = event(ids[1].0, at(3, 2), vec![e2]);
        let expected = Passage::new().and_bass(vec![chord, single]).project();
        let proposal = room.studio.service().proposal(proposal.unwrap()).unwrap();
        assert_eq!(proposal.candidate(), Some(&expected));
        assert_eq!(proposal.selection().unwrap().changes, [second, third, tone]);

        // Only the version's own changes can be chosen, and at least one.
        let (_, foreign) = room.staged(key, 2, open([fret(2)]));
        let unknown = Err(WorkError::UnknownChange(foreign[0]).into());
        assert_eq!(room.studio.select(state, &[second, foreign[0]]), unknown);
        let nothing = Err(WorkError::NothingSelected.into());
        assert_eq!(room.studio.select(state, &[]), nothing);
    }

    #[test]
    fn a_tie_needs_both_of_its_notes_and_both_move_together() {
        // C2 on the last beat of bar 3, held into bar 4.
        let held = |position| insert(bass_voice(), position, fretted(3, 3));
        let batch = [held(at(3, 3)), held(at(4, 0)), tie()];
        let (mut room, key, state, changes) = Room::with_work(batch);
        let [from, to, tied] = [0, 1, 2].map(|index| changes[index]);
        let without = room.studio.select(state, &[from, tied]);
        assert_eq!(without, missing(tied, &[to]));
        let without = room.studio.select(state, &[tied, to]);
        assert_eq!(without, missing(tied, &[from]));

        // One end alone would break the tie, so D2 for both is one change.
        let ends = [0, 1].map(|index| room.added(state, index));
        let both = stage(state, ends.map(|(_, note)| refret(note, 3, 5)));
        let (state, changes) = room.staged(key, 2, both);
        let [raised] = changes[..] else {
            panic!("one change of two commands, not {changes:?}");
        };
        let without = room.studio.select(state, &[raised]);
        assert_eq!(without, missing(raised, &[from, to, tied]));
        let whole = room.studio.select(state, &[from, to, tied, raised]);
        let d2 = |note| Note::fretted(note, pitch(Step::D, 2), stop(3, 5));
        let [first, second] = ends;
        let mut expected = Passage::new().and_bass(vec![
            event(first.0, at(3, 3), vec![d2(first.1)]),
            event(second.0, at(4, 0), vec![d2(second.1)]),
        ]);
        expected.ties = vec![Tie::new(first.1, second.1)];
        let whole = room.studio.service().proposal(whole.unwrap()).unwrap();
        assert_eq!(whole.candidate(), Some(&expected.project()));
    }

    #[test]
    fn a_mock_control_needs_the_change_that_added_its_device() {
        let (mut room, key, state, _) = Room::with_work([]);
        let (state, added) = room.with_drive(key, 2, state);
        let turn = MockCommand::Set {
            part: guitar(),
            device: MockDevice::Drive,
            amount: Percent::new(40).unwrap(),
        };
        let turned = room.ask(key, 3, tune(state, [turn]));
        let Ok(Reply::Tuned { state, changes }) = turned else {
            panic!("the drive has a control, not {turned:?}");
        };
        let (change, missing) = (changes[0], added[0]);
        let orphan = MockError::MissingPrerequisite { change, missing };
        let without = room.studio.select_sound(state, &[change]);
        assert_eq!(without, Err(orphan.into()));

        let current = room.studio.sound();
        let both = room.studio.select_sound(state, &[change, missing]);
        let rack = room.studio.rack(both.unwrap()).unwrap();
        let amounts: Vec<_> = rack.units().iter().map(|unit| unit.amount.get()).collect();
        assert_eq!(amounts, [40]);
        // The sound of the project is still the empty rack.
        assert_eq!(room.studio.sound(), current);
        assert_eq!(room.studio.rack(current), Some(&MockRack::default()));
        // Once the musician changes it, the old changes do not fit any more.
        room.studio.set_sound(MockRack::default());
        let late = room.studio.select_sound(state, &[change, missing]);
        assert_eq!(late, Err(MockError::SoundChanged.into()));
        // The run itself goes on with the sound that it began with.
        let (fresh, _) = room.staged(key, 4, open([]));
        assert_eq!(fresh.sound, current);
    }

    #[test]
    fn undo_does_not_make_old_work_fresh() {
        // The agent fills beat 2 of bar 1. The musician fills the same gap,
        // drops string 6 to D or takes the agent's note, and then undoes it.
        let rest = Command::InsertRest {
            voice: guitar_voice(),
            position: at(1, 1),
            value: quarter(),
        };
        let mut strings = Tuning::standard_guitar().open_strings().to_vec();
        strings[5] = pitch(Step::D, 2);
        let drop_d = Tuning::new(strings).unwrap();
        let fallback_key = g_major();
        let retune = Command::RetunePart {
            part: guitar(),
            instrument: FrettedInstrument::guitar(drop_d, Fret::new(22), Capo::NONE).unwrap(),
            policy: RetunePolicy::PreserveFrets { fallback_key },
        };
        let gap = cell(guitar_voice(), 1);
        let neck = Dependency::Instrument(guitar());
        for (touch, fact) in [(Some(rest), gap), (Some(retune), neck), (None, gap)] {
            let batch = [insert(guitar_voice(), at(1, 1), fretted(2, 0)), bass_c2()];
            let (mut room, _, old, changes) = Room::with_work(batch.clone());
            let (on_guitar, on_bass) = changes.split_at(1);
            let (proposal, review) = room.reviewed(old, on_guitar);
            let twin = room.reviewed(old, on_guitar);
            match touch {
                Some(command) => drop(room.play(command)),
                None => drop(room.approve(twin.0, twin.1).unwrap()),
            }
            room.act(Action::Undo).unwrap();
            assert_eq!(room.main(), &Passage::new().project());

            let (work, changed) = (old.version, vec![fact]);
            let gone = Err(WorkError::BaseChanged {
                work,
                changed: vec![fact],
            }
            .into());
            assert_eq!(room.studio.select(old, on_guitar), gone);
            let stale = CommandError::StaleProposal { proposal, changed };
            assert_eq!(room.approve(proposal, review), Err(stale));
            // The bass note read neither.
            room.studio.select(old, on_bass).unwrap();

            // The same work on the latest revision is new work.
            let key = room.start(everything(), ROOMY);
            let (new, changes) = room.staged(key, 1, open(batch));
            let proposal = room.studio.select(new, &changes[..1]).unwrap();
            let mismatch = CommandError::ReviewMismatch { review, proposal };
            assert_eq!(room.approve(proposal, review), Err(mismatch));
            assert_eq!(room.studio.select(old, on_guitar), gone);
            assert_eq!(room.main(), &Passage::new().project());
            let review = room.read(proposal);
            room.approve(proposal, review).unwrap();
        }
    }
}

mod rights {
    use super::*;

    #[test]
    fn each_target_shows_its_own_part_of_the_project_and_nothing_else() {
        // Each line takes out of the view what its target should put there.
        type Take = fn(&mut View) -> bool;
        let form = |view: &mut View| view.form.take() == Some((1..=8).map(bar).collect());
        let table: [(Target, Take); 7] = [
            (Target::Form, form),
            (Target::Tempo, |view| view.tempo.take().is_some()),
            (Target::Grid, |view| view.grid.take().is_some()),
            (Target::ScoreStructure, |view| view.parts.take().is_some()),
            (Target::Instrument(bass()), |view| {
                let instruments = view.instruments.drain(..);
                instruments.map(|(part, _)| part).eq([bass()])
            }),
            (Target::StaffMarkings(bass_voice().staff()), |view| {
                let markings = view.markings.drain(..);
                markings.map(|shown| shown.staff).eq([bass_voice().staff()])
            }),
            (Target::Track(track()), |view| {
                let tracks = view.tracks.drain(..);
                tracks.map(|shown| shown.id()).eq([track()])
            }),
        ];
        let mut room = Room::new();
        for (target, take) in table {
            let key = room.start(split([target.clone()], []), PLAN);
            let mut view = room.seen(key, None).unwrap();
            assert!(take(&mut view), "{target:?}");
            assert_eq!(view, View::default(), "{target:?}");
        }
    }

    #[test]
    fn a_caller_sees_neither_what_it_only_edits_nor_what_the_musician_does() {
        let mut room = Room::new();
        let shown = || measures(guitar(), [1]);
        let rights = split([shown()], [shown(), measures(bass(), [3])]);
        let key = room.start(rights, PLAN);
        let (state, _) = room.staged(key, 1, open([fret(2), bass_c2()]));
        room.play(fret(5));
        room.play(answer_with_d4());
        let (later, _) = room.staged(key, 2, open([]));
        for (version, passage) in [
            (None, Passage::new()),
            (Some(state), Passage::with_fret_two()),
            (Some(later), Passage::new()),
        ] {
            let project = passage.project();
            let voice = guitar_voice();
            let riff = project.score().unwrap().voice(voice).unwrap();
            let bar_one = VoiceView {
                part: guitar(),
                voice,
                measure: bar(1),
                events: riff.events().to_vec(),
                grace_events: vec![],
            };
            let expected = View {
                music: vec![bar_one],
                notes: vec![project.describe_note(g1()).unwrap()],
                ..View::default()
            };
            assert_eq!(room.seen(key, version), Ok(expected));
        }
    }

    #[test]
    fn each_right_is_denied_on_its_own() {
        use Right::{Edit, Propose, Read, Render, Tune};
        // A request says what to do and with which work. It has no field for a
        // right, a limit or a deadline, or this match would not compile.
        let needs = |action: &RunAction| match action {
            RunAction::Open {
                playability: _,
                commands: _,
            }
            | RunAction::Stage { on: _, commands: _ } => Edit,
            RunAction::Tune { on: _, commands: _ } => Tune,
            RunAction::Propose {
                from: _,
                changes: _,
            } => Propose,
            RunAction::Render { of: _, frames: _ } => Render,
        };
        for missing in [Read, Edit, Tune, Propose, Render] {
            let mut rights = everything();
            match missing {
                Read => rights.music.read.clear(),
                Edit => rights.music.edit.clear(),
                // The sound is granted part by part.
                Tune => rights.tune = vec![bass()],
                Propose => rights.propose = false,
                Render => rights.render = false,
            }
            let (mut room, key, state, changes) = Room::with_work([fret(2)]);
            let (other, _) = room.staged(key, 2, open([]));
            // A wider request later gives nothing back.
            room.studio.narrow(key.run, &rights).unwrap();
            let key = room.studio.narrow(key.run, &everything()).unwrap();
            let denied = |right| (right == missing).then_some(Refusal::Denied(right));
            assert_eq!(room.seen(key, Some(state)).err(), denied(Read));
            let actions = [
                render(state, 1),
                propose(state, &changes),
                tune(other, [add_drive(bass()), add_drive(guitar())]),
                stage(state, [bass_c2()]),
                open([]),
            ];
            for (number, action) in (3..).zip(actions) {
                let before = room.studio.status(key.run);
                let right = needs(&action);
                let answer = room.ask(key, number, action).err();
                if (missing, right) == (Edit, Propose) {
                    // Nothing it could offer lies within the grant any more.
                    assert!(matches!(answer, Some(Refusal::Project(_))));
                } else {
                    assert_eq!(answer, denied(right));
                }
                // Only a request that was denied is free.
                let free = room.studio.status(key.run) == before;
                assert_eq!(free, right == missing);
            }
        }
    }

    #[test]
    fn hidden_and_missing_music_get_the_same_answer() {
        const NOWHERE: u128 = 0xDEAD;
        let rewrite = |id| Command::ChangeWrittenPitch {
            note: note(id),
            written: pitch(Step::D, 4),
            string: None,
        };
        let copy = |number| Command::CopyMeasures {
            source: vec![bar(number)],
            target_start: bar(1),
            scope: CopyScope::Parts(vec![guitar()]),
        };
        let cut = |id| Command::SplitClip {
            clip: ClipId::new(id).unwrap(),
            at: SourceFrame::new(10),
        };
        let open_string = |voice, number| insert(voice, at(number, 0), fretted(1, 0));
        // Another part, another bar, another track and its source, each with
        // one that the passage does not have.
        let pairs = [
            [0x5002, NOWHERE].map(rewrite),
            [0x3004, NOWHERE].map(|staff| open_string(voice(staff), 1)),
            [2, NOWHERE].map(|number| open_string(guitar_voice(), number)),
            [2, NOWHERE].map(copy),
            [0x8103, NOWHERE].map(cut),
            [0x9003, NOWHERE].map(|source| add_clip(track(), source, None)),
        ];
        // What reaches out of the bar or belongs to the whole project.
        let [from, to] = [g1(), c4()].map(NoteRef::Existing);
        let (at, mark) = (PerformancePosition::ORIGIN, TempoMark::DEFAULT);
        let (order, measure) = (vec![bar(1)], bar(1));
        let shared = [
            Command::AddTie { from, to },
            Command::SetTempo { at, mark },
            Command::ChangeForm { order },
            Command::DeleteMeasure { measure },
        ];
        let mut room = Room::new();
        let granted = [measures(guitar(), [1]), Target::Track(track())];
        let key = room.start(music(granted), ROOMY);
        let (state, _) = room.staged(key, 1, open([]));
        let commands = pairs.into_iter().flatten().chain(shared);
        for (number, command) in (2..).zip(commands) {
            let answer = room.ask(key, number, stage(state, [fret(2), command.clone()]));
            assert_eq!(answer, out_of_scope(1), "{command:?}");
        }
        assert_eq!(room.work(state).candidate(), &Passage::new().project());
        assert_eq!(room.work(state).revision(), state.revision);
    }

    #[test]
    fn a_refusal_names_nothing_that_its_caller_may_not_read() {
        let withheld = Err(Refusal::Project(WorkError::Withheld));
        let mut room = Room::new();
        // A new note on top of the piano's chord, whose event is hidden.
        let written = pitch(Step::G, 4);
        let on_top = insert(right_hand(), at(2, 0), NoteInput::Pitched { written });
        let answer = || [measures(piano(), [2])];
        let key = room.start(split([], answer()), ROOMY);
        assert_eq!(room.ask(key, 1, open([on_top.clone()])), withheld);
        let key = room.start(music(answer()), ROOMY);
        let (voice, other) = (right_hand(), EventId::new(0x4002).unwrap());
        let reason = Rejection::Overlap { voice, other };
        let told = CommandError::Rejected { command: 0, reason };
        assert_eq!(room.ask(key, 1, open([on_top])), Err(told.into()));

        // A clip on a hidden track is linked to bar 8, so bar 8 must stay.
        let link = Occurrence::new(bar(8), 1).ok();
        room.play(add_clip(private_track(), 0x9003, link));
        let order = (1..=7).map(bar).collect();
        let key = room.start(music([Target::Form]), ROOMY);
        let shorter = open([Command::ChangeForm { order }]);
        assert_eq!(room.ask(key, 1, shorter), withheld);

        // A note at the end of bar 1 is held into bar 2, which is hidden.
        let held = |position| insert(guitar_voice(), position, fretted(2, 0));
        let batch = edit([held(at(1, 3)), held(at(2, 0)), tie()]);
        let (_, note) = published(&room.act(batch).unwrap());
        let key = room.start(music([measures(guitar(), [1])]), ROOMY);
        assert_eq!(room.seen(key, None).unwrap().ties, []);
        let moved = open([refret(note, 2, 1)]);
        assert_eq!(room.ask(key, 1, moved), withheld);
        let deleted = open([Command::DeleteNote { note }]);
        assert_eq!(room.ask(key, 2, deleted), withheld);
    }

    #[test]
    fn a_late_offer_names_nothing_that_its_caller_may_not_read() {
        // The agent may change the first bar of the guitar without reading it.
        let mut room = Room::new();
        let mut rights = split([], [measures(guitar(), [1])]);
        rights.propose = true;
        let key = room.start(rights, ROOMY);
        let (state, changes) = room.staged(key, 1, open([fret(2)]));
        room.play(fret(5));
        let withheld = Err(Refusal::Project(WorkError::Withheld));
        assert_eq!(room.ask(key, 2, propose(state, &changes)), withheld);
    }

    #[test]
    fn a_caller_that_is_printed_shows_nothing_it_was_not_granted() {
        let mut room = Room::new();
        room.start(music([measures(guitar(), [1])]), PLAN);
        let printed = format!("{:?}", room.studio.caller(AGENT));
        let hidden = [format!("{:?}", c4()), format!("{:?}", private_track())];
        let shown = hidden.map(|name| printed.contains(&name));
        assert_eq!(shown, [false, false], "the piano's note, the private track");
    }

    #[test]
    fn a_caller_reaches_only_its_own_runs() {
        const RIVAL: CallerId = CallerId::new(0xB1);
        // The agent, its rival and the musician all use operation 1.
        let (mut room, mine, state, changes) = Room::with_work([fret(2)]);
        let theirs = room.start_for(RIVAL, everything(), ROOMY);
        let mut rival = room.studio.caller(RIVAL);
        rival.submit(theirs, operation(1), open([fret(3)])).unwrap();
        room.play(answer_with_d4());
        let job = room.dispatch(mine, 2, state, 1).job();
        let chosen = room.studio.select(state, &changes).unwrap();
        let sound = room.studio.sound();
        let audition = room.studio.audition(chosen, sound, frames(1)).unwrap();
        let before = room.studio.status(mine.run);

        // With the key of another run it gets nothing, not even a retry.
        let mut rival = room.studio.caller(RIVAL);
        let unknown = Some(Refusal::UnknownRun);
        assert_eq!(rival.status(mine).err(), unknown);
        assert_eq!(rival.read(mine, None).err(), unknown);
        assert_eq!(rival.job(mine, job).err(), unknown);
        let retry = rival.submit(mine, operation(1), open([fret(2)]));
        assert_eq!(retry.err(), unknown);
        // With its own key the work of the other run is not there.
        let unknown = Some(Refusal::UnknownVersion(state.version));
        assert_eq!(rival.read(theirs, Some(state.version)).err(), unknown);
        let actions = [
            stage(state, [fret(5)]),
            tune(state, [add_drive(guitar())]),
            propose(state, &changes),
            render(state, 1),
        ];
        for (number, action) in (2..).zip(actions) {
            let answer = rival.submit(theirs, operation(number), action);
            assert_eq!(answer.err(), unknown);
        }
        assert_eq!(rival.job(theirs, job), Err(Refusal::UnknownJob(job)));
        assert_eq!(room.studio.status(mine.run), before);

        // What the musician listens to is not the agent's business, and
        // neither is another project or an earlier session.
        let mut agent = room.studio.caller(AGENT);
        let unknown = Err(Refusal::UnknownJob(audition));
        assert_eq!(agent.job(mine, audition), unknown);
        let mut elsewhere = mine;
        elsewhere.project = ProjectId::new(0x7002).unwrap();
        let mut earlier = mine;
        earlier.session = earlier_session();
        for (key, refusal) in [
            (elsewhere, Refusal::WrongProject),
            (earlier, Refusal::WrongSession),
        ] {
            assert_eq!(agent.status(key).err(), Some(refusal.clone()));
            assert_eq!(agent.read(key, None).err(), Some(refusal.clone()));
            let retry = agent.submit(key, operation(1), open([fret(2)]));
            assert_eq!(retry.err(), Some(refusal));
        }
    }

    #[test]
    fn a_note_of_two_passes_needs_a_grant_of_both() {
        // Bars 1 and 2 play twice.
        let repeated = |mut passage: Passage| {
            passage.form = vec![1, 2, 1, 2, 3, 4, 5, 6, 7, 8];
            passage
        };
        let pass = |number: &u32| Occurrence::new(bar(1), *number).unwrap();
        let passes = |part, numbers: &[u32]| {
            let occurrences = numbers.iter().map(pass).collect();
            Target::Occurrences { part, occurrences }
        };
        // One pass, a pass that is never played, or the other pass of another
        // part. Several runs of one caller do not add up either.
        let mut room = Room::with(repeated(Passage::new()));
        for targets in [
            vec![passes(guitar(), &[1])],
            vec![passes(guitar(), &[2])],
            vec![passes(guitar(), &[3])],
            vec![passes(guitar(), &[1, 3])],
            vec![passes(guitar(), &[1]), passes(piano(), &[2])],
        ] {
            let key = room.start(music(targets), ROOMY);
            assert_eq!(room.ask(key, 1, open([fret(2)])), out_of_scope(0));
            assert_eq!(room.seen(key, None), Ok(View::default()));
        }
        // Playing bar 1 once in the version does not widen the grant: in the
        // project the second pass is still there. The stage is refused
        // already, so nothing is staged that could never be selected.
        let order = (1..=8).map(bar).collect();
        let once = open([Command::ChangeForm { order }]);
        let rights = music([passes(guitar(), &[1]), Target::Form]);
        let key = room.start(rights, ROOMY);
        let (state, _) = room.staged(key, 1, once);
        let widened = room.ask(key, 2, stage(state, [fret(2)]));
        assert_eq!(widened, out_of_scope(0));
        assert_eq!(room.seen(key, Some(state)).unwrap().music, []);

        // Both passes in one grant, together or one by one.
        for targets in [
            vec![passes(guitar(), &[1, 2])],
            vec![passes(guitar(), &[2]), passes(guitar(), &[1])],
        ] {
            let mut room = Room::with(repeated(Passage::new()));
            let key = room.start(music(targets), ROOMY);
            let (state, changes) = room.staged(key, 1, open([fret(2)]));
            let (proposal, review) = room.reviewed(state, &changes);
            let shown = room.studio.service().proposal(proposal).unwrap();
            assert_eq!(shown.occurrences(), [1, 2].map(|number| pass(&number)));
            room.approve(proposal, review).unwrap();
            let expected = repeated(Passage::with_fret_two());
            assert_eq!(room.main(), &expected.project());
        }
    }
}

mod review {
    use super::*;

    #[test]
    fn a_review_counts_only_for_the_selection_it_saw() {
        let (mut room, _, state, changes) = Room::with_work([fret(2), bass_c2()]);
        let (small, saw_small) = room.reviewed(state, &changes[..1]);
        let (proposal, first_look) = room.reviewed(state, &changes);
        let review = saw_small;
        let mismatch = CommandError::ReviewMismatch { review, proposal };
        assert_eq!(room.approve(proposal, saw_small), Err(mismatch));
        // A second look replaces the first.
        let second_look = room.read(proposal);
        let replaced = CommandError::ReviewRevoked(first_look);
        assert_eq!(room.approve(proposal, first_look), Err(replaced));
        room.approve(proposal, second_look).unwrap();
        // The small selection is part of what was published.
        let again = room.approve(small, saw_small);
        assert!(matches!(again, Err(CommandError::StaleProposal { .. })));
        assert_eq!(room.desk().2.len(), 1);
    }

    #[test]
    fn approval_as_heard_needs_a_render_of_this_result_with_the_current_sound() {
        let hear = |room: &mut Room, proposal| room.studio.review(proposal, Evidence::Audition);
        let play_back = |room: &mut Room, proposal, sound, report| {
            let job = room.studio.audition(proposal, sound, frames(48_000));
            let ticket = room.studio.ticket(job.unwrap()).unwrap();
            assert_eq!(Some(ticket.sound()), room.studio.rack(sound));
            // Nobody has heard it before the worker is done.
            assert_eq!(hear(room, proposal), Err(Refusal::Unheard(proposal)));
            room.studio.deliver(&ticket, report).unwrap();
            ticket
        };
        let (mut room, key, state, changes) = Room::with_work([fret(2), bass_c2()]);
        let (state, drive) = room.with_drive(key, 2, state);
        let guitar_edit = room.studio.select(state, &changes[..1]).unwrap();
        let bass_note = room.studio.select(state, &changes[1..]).unwrap();
        let trial = room.studio.select_sound(state, &drive).unwrap();
        let current = room.studio.sound();
        let unheard = Err(Refusal::Unheard(guitar_edit));

        // The agent's own render, a failed one, another selection and another
        // sound do not count.
        let ticket = room.dispatch(key, 3, state, 1);
        assert_eq!(Some(ticket.sound()), room.studio.rack(trial));
        room.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        for (proposal, sound, report) in [
            (guitar_edit, current, Delivery::Failed),
            (bass_note, current, Delivery::Rendered),
            (guitar_edit, trial, Delivery::Rendered),
        ] {
            play_back(&mut room, proposal, sound, report);
            assert_eq!(hear(&mut room, guitar_edit), unheard);
        }
        play_back(&mut room, guitar_edit, current, Delivery::Rendered);
        let heard = hear(&mut room, guitar_edit).unwrap();

        // The same devices again are another sound.
        let next = room.studio.set_sound(MockRack::default());
        let stale = |review| Err(CommandError::AuditionStale(review));
        assert_eq!(room.approve(guitar_edit, heard), stale(heard));
        assert_eq!(hear(&mut room, guitar_edit), unheard);
        // So is the same sound under other music.
        play_back(&mut room, guitar_edit, next, Delivery::Rendered);
        let heard = hear(&mut room, guitar_edit).unwrap();
        room.play(answer_with_d4());
        assert_eq!(room.approve(guitar_edit, heard), stale(heard));
        // It cannot be played back without the D4 that would now join it.
        let outdated = room.studio.audition(guitar_edit, next, frames(1));
        assert!(matches!(outdated, Err(Refusal::Project(_))));
        // The musician can still approve the score alone.
        let read = room.read(guitar_edit);
        room.approve(guitar_edit, read).unwrap();
        let expected = Passage::with_fret_two().and_d4();
        assert_eq!(room.main(), &expected.project());

        // What was heard is what an approval publishes. The bass note is
        // selected again, to hear it with the music of now.
        let bass_note = room.studio.select(state, &changes[1..]).unwrap();
        let ticket = play_back(&mut room, bass_note, next, Delivery::Rendered);
        let heard = hear(&mut room, bass_note).unwrap();
        room.approve(bass_note, heard).unwrap();
        assert_eq!(room.main(), ticket.music());
    }
}

mod endings {
    use super::*;

    /// What a run has in hand when it ends.
    struct Work {
        key: RunKey,
        state: VersionState,
        changes: Vec<ChangeId>,
        chosen: ProposalId,
        review: ReviewId,
        ticket: RenderTicket,
        /// The approval of an earlier change of the run, and its receipt.
        done: (Request, Receipt),
    }

    fn at_work(room: &mut Room) -> Work {
        let mut limits = ROOMY;
        limits.duration = Duration::from_secs(30);
        let key = room.start(everything(), limits);
        let (state, changes) = room.staged(key, 1, open([bass_c2(), fret(2)]));
        let (proposal, review) = room.reviewed(state, &changes[..1]);
        let approval = room.request(Action::Approve { proposal, review });
        let receipt = room.studio.submit(approval.clone()).unwrap();
        let (chosen, review) = room.reviewed(state, &changes[1..]);
        Work {
            key,
            state,
            changes,
            chosen,
            review,
            ticket: room.dispatch(key, 2, state, 48_000),
            done: (approval, receipt),
        }
    }

    const WAYS: &str = "status read job retry open stage tune propose render deliver \
        select select-sound audition narrow cancel review approve";

    /// Tries one way to go on with the work of a run, and returns the refusal.
    fn go_on(room: &mut Room, work: &Work, way: &str) -> Option<Refusal> {
        let (key, state, chosen) = (work.key, work.state, work.chosen);
        let guitar_edit = &work.changes[1..];
        let sound = room.studio.sound();
        let studio = &mut room.studio;
        match way {
            "status" => studio.caller(AGENT).status(key).err(),
            "read" => room.seen(key, Some(state)).err(),
            "job" => studio.caller(AGENT).job(key, work.ticket.job()).err(),
            "retry" => room.ask(key, 1, open([bass_c2(), fret(2)])).err(),
            "open" => room.ask(key, 3, open([])).err(),
            "stage" => room.ask(key, 3, stage(state, [fret(3)])).err(),
            "tune" => room.ask(key, 3, tune(state, [add_drive(bass())])).err(),
            "propose" => room.ask(key, 3, propose(state, guitar_edit)).err(),
            "render" => room.ask(key, 3, render(state, 1)).err(),
            "deliver" => studio.deliver(&work.ticket, Delivery::Rendered).err(),
            "select" => studio.select(state, guitar_edit).err(),
            "select-sound" => studio.select_sound(state, &[]).err(),
            "audition" => studio.audition(chosen, sound, frames(1)).err(),
            "narrow" => studio.narrow(key.run, &everything()).err(),
            "cancel" => studio.cancel(key.run).err(),
            "review" => studio.review(chosen, Evidence::ScoreOnly).err(),
            "approve" => room.approve(chosen, work.review).err().map(Refusal::from),
            _ => panic!("there is no way to {way}"),
        }
    }

    #[test]
    fn every_way_to_go_on_is_open_until_the_end_and_shut_after_it() {
        for way in WAYS.split_whitespace() {
            // The last nanosecond before the deadline still counts.
            let mut room = Room::new();
            let work = at_work(&mut room);
            room.wait(Duration::from_nanos(29_999_999_999));
            assert_eq!(go_on(&mut room, &work, way), None, "{way}");

            for over in [Refusal::Expired, Refusal::Cancelled] {
                let mut room = Room::new();
                let work = at_work(&mut room);
                let desk = room.desk();
                match over {
                    Refusal::Cancelled => room.studio.cancel(work.key.run).unwrap(),
                    _ => room.wait(Duration::from_secs(30)),
                }
                // A review and an approval ask the project, whose grant is gone.
                let grant = room.work(work.state).grant();
                let expected = match way {
                    "review" | "approve" => CommandError::GrantRevoked(grant).into(),
                    _ => over,
                };
                assert_eq!(go_on(&mut room, &work, way), Some(expected), "{way}");
                assert_eq!(room.desk(), desk, "{way}");
            }
        }
    }

    #[test]
    fn the_end_stops_the_worker_and_keeps_what_was_done() {
        for end in [RunState::Expired, RunState::Cancelled] {
            let mut room = Room::new();
            let work = at_work(&mut room);
            let desk = room.desk();
            let before = room.studio.status(work.key.run).unwrap();
            // The musician is listening to the selection as well.
            let sound = room.studio.sound();
            let audition = room.studio.audition(work.chosen, sound, frames(1));
            let audition = room.studio.ticket(audition.unwrap()).unwrap();
            let tickets = [&work.ticket, &audition];
            assert!(!tickets.iter().any(|ticket| ticket.is_stopped()));
            match end {
                RunState::Cancelled => room.studio.cancel(work.key.run).unwrap(),
                _ => room.wait(Duration::from_secs(30)),
            }
            // The last safe version stays, and the job is not paid back.
            let status = room.studio.status(work.key.run).unwrap();
            assert_eq!((status.state, status.versions), (end, before.versions));
            assert_eq!(status.left.frames, before.left.frames);
            assert_eq!(room.work(work.state).candidate(), work.ticket.music());
            // The workers learn it, and nothing they say later matters.
            for ticket in tickets {
                assert!(ticket.is_stopped());
                let late = room.studio.deliver(ticket, Delivery::Rendered);
                assert!(late.is_err());
                assert_eq!(room.studio.job(ticket.job()), Some(JobState::Stopped));
                assert!(room.studio.ticket(ticket.job()).is_none());
            }

            // What was published before has its receipt and its step.
            let (approval, receipt) = work.done;
            assert_eq!(room.studio.submit(approval), Ok(receipt.clone()));
            assert_eq!(room.desk(), desk);
            let published = receipt.transaction().unwrap();
            room.act(Action::UndoTransaction(published)).unwrap();
            assert_eq!(room.main(), &Passage::new().project());
            room.act(Action::Redo).unwrap();
            assert_eq!(room.main(), &desk.0);
        }
    }

    #[test]
    fn no_job_runs_on_when_the_deadline_comes_during_its_request() {
        // This clock moves on by a nanosecond whenever the studio looks at it.
        let mut room = Room::new();
        let wall = Arc::clone(&room.clock);
        let read = move || Duration::from_nanos(wall.fetch_add(1, Ordering::Relaxed));
        let service = CommandService::open(Passage::new().project(), session());
        room.studio = Studio::new(service, read);
        let end = room.clock.load(Ordering::Relaxed) + 30_000_000_000;
        let key = room.start(everything(), PLAN);
        let (state, _) = room.staged(key, 1, open([]));

        // The first look finds the run in its last nanosecond, the next one
        // finds it over. The render may start or not, but it does not go on.
        room.clock.store(end - 1, Ordering::Relaxed);
        let answer = room.ask(key, 2, render(state, 1));
        let status = room.studio.status(key.run).unwrap();
        assert_eq!(status.state, RunState::Expired);
        if let Ok(Reply::Rendering { job }) = answer {
            assert_eq!(room.studio.job(job), Some(JobState::Stopped));
        }
    }

    #[test]
    fn what_ends_one_run_leaves_the_others_alone() {
        let (mut room, key, state, changes) = Room::with_work([fret(2)]);
        let (proposal, review) = room.reviewed(state, &changes);
        let ticket = room.dispatch(key, 2, state, 1);
        // Three other runs: one is cancelled, one is narrowed, and the time of
        // both that are left runs out.
        let [cancelled, narrowed, _] = [(); 3].map(|()| room.start(everything(), PLAN));
        room.studio.cancel(cancelled.run).unwrap();
        room.studio.narrow(narrowed.run, &everything()).unwrap();
        room.wait(PLAN.duration);
        assert_eq!(
            room.studio.status(narrowed.run).unwrap().state,
            RunState::Expired
        );
        room.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        room.approve(proposal, review).unwrap();
    }

    #[test]
    fn narrowing_leaves_no_old_review_key_or_job_and_gives_nothing_back() {
        let mut room = Room::new();
        let mut limits = ROOMY;
        limits.jobs = 1;
        let key = room.start(everything(), limits);
        let batch = || open([fret(2), bass_c2()]);
        let (state, changes) = room.staged(key, 1, batch());
        let (first, saw_first) = room.reviewed(state, &changes[..1]);
        let (both, saw_both) = room.reviewed(state, &changes);
        let old = room.dispatch(key, 2, state, 1_000);
        let desk = room.desk();

        // The bass is taken away.
        room.wait(Duration::from_secs(600));
        let mut rights = everything();
        rights.music = music([measures(guitar(), 1..=8)]).music;
        rights.tune.clear();
        let new = room.studio.narrow(key.run, &rights).unwrap();
        let seen = room.seen(new, Some(state)).unwrap().music;
        assert_eq!(seen.len(), 8);
        assert!(seen.iter().all(|shown| shown.part == guitar()));
        let current = new.generation;
        assert_eq!((key.generation.get(), current.get()), (1, 2));
        let superseded = Some(Refusal::Superseded { current });
        let mut agent = room.studio.caller(AGENT);
        assert_eq!(agent.status(key).err(), superseded);
        assert_eq!(agent.read(key, None).err(), superseded);
        assert_eq!(agent.job(key, old.job()).err(), superseded);
        // An old key does nothing, and a new key does no old operation again.
        assert_eq!(room.ask(key, 1, batch()).err(), superseded);
        assert_eq!(room.ask(key, 3, batch()).err(), superseded);
        let conflict = Err(Refusal::OperationConflict(operation(1)));
        assert_eq!(room.ask(new, 1, batch()), conflict);
        for (proposal, review) in [(first, saw_first), (both, saw_both)] {
            let revoked = Err(CommandError::ReviewRevoked(review));
            assert_eq!(room.approve(proposal, review), revoked);
        }
        // Another look does not help the selection with the bass note.
        let look = room.studio.review(both, Evidence::ScoreOnly);
        let refused = look.and_then(|review| Ok(room.approve(both, review)?));
        let bass_bar = cell(bass_voice(), 3);
        assert_eq!(refused, Err(beyond(&room, state, bass_bar)));

        // The late end of the old job neither counts nor frees the slot.
        let next = room.dispatch(new, 4, state, 1_000);
        assert!(old.is_stopped());
        let over = Err(Refusal::JobOver(old.job()));
        assert_eq!(room.studio.deliver(&old, Delivery::Rendered), over);
        assert_eq!(room.studio.job(old.job()), Some(JobState::Stopped));
        assert_eq!(room.studio.job(next.job()), Some(JobState::Running));
        assert_eq!(room.ask(new, 5, render(state, 1)), Err(Refusal::Busy));

        // Asking for everything again gives back neither the bass nor time.
        let last = room.studio.narrow(key.run, &everything()).unwrap();
        assert_eq!(room.ask(last, 6, open([bass_c2()])), out_of_scope(0));
        let denied = Err(Refusal::Denied(Right::Tune));
        let drive = tune(state, [add_drive(guitar())]);
        assert_eq!(room.ask(last, 7, drive), denied);
        let left = room.studio.status(key.run).unwrap().left;
        assert_eq!(left.duration, Duration::from_secs(3_000));
        assert_eq!((left.iterations, left.frames), (998, 998_000));
        assert_eq!(room.desk(), desk);
        // What the grant still covers needs a new review and no more.
        let review = room.read(first);
        room.approve(first, review).unwrap();
        assert_eq!(room.main(), &Passage::with_fret_two().project());
    }
}

mod limits {
    use super::*;

    fn left(room: &mut Room, key: RunKey) -> Limits {
        room.studio.status(key.run).unwrap().left
    }

    fn over(resource: Resource, requested: u64, left: u64) -> Result<Reply, Refusal> {
        Err(Refusal::OverBudget {
            resource,
            requested,
            left,
        })
    }

    #[test]
    fn three_iterations_are_three_over_failures_and_sibling_versions() {
        let mut room = Room::new();
        let key = room.start(everything(), PLAN);
        let (state, changes) = room.staged(key, 1, open([fret(2)]));
        let too_long = || stage(state, [bass_g2(3, 4)]);
        let failed = room.ask(key, 2, too_long());
        assert!(matches!(failed, Err(Refusal::Project(_))));
        // A failure is paid for, and its retry is the same failure for free.
        assert_eq!(room.ask(key, 2, too_long()), failed);
        assert_eq!(left(&mut room, key).iterations, 1);
        let (other, _) = room.staged(key, 3, open([]));
        let spent = left(&mut room, key);
        assert_eq!((spent.iterations, spent.commands), (0, 10));

        let fourth = [
            open([fret(3)]),
            open([]),
            stage(state, [fret(3)]),
            stage(other, [fret(3)]),
            tune(other, [add_drive(guitar())]),
        ];
        let refused = over(Resource::Iterations, 1, 0);
        for (number, action) in (4..).zip(fourth) {
            assert_eq!(room.ask(key, number, action), refused);
        }
        // An accepted operation still has its reply, and nothing more happens.
        let retry = room.staged(key, 1, open([fret(2)]));
        assert_eq!(retry, (state, changes.clone()));
        // The musician's choice costs the run nothing.
        room.studio.select(state, &changes).unwrap();
        assert_eq!(left(&mut room, key), spent);
        let status = room.studio.status(key.run).unwrap();
        assert_eq!(status.versions, [state, other]);
    }

    #[test]
    fn the_thirteenth_command_is_refused_before_any_of_its_batch_runs() {
        // The same work with and without a batch that is too large.
        let work = |too_much: bool| {
            let mut room = Room::new();
            let mut limits = PLAN;
            limits.iterations = 100;
            let key = room.start(everything(), limits);
            let four = [0, 1, 2, 3].map(|beat| bass_g2(3, beat));
            let (state, _) = room.staged(key, 1, open(four));
            let (state, changes) = room.staged(key, 2, stage(state, [2, 3, 2].map(fret)));
            // A proposal and a render are one command each.
            room.ask(key, 3, propose(state, &changes)).unwrap();
            let ticket = room.dispatch(key, 4, state, 1);
            room.studio.deliver(&ticket, Delivery::Rendered).unwrap();
            let before = left(&mut room, key);
            assert_eq!(before.commands, 3);
            if too_much {
                let four = [4, 5, 6, 7].map(|number| bass_g2(number, 0));
                let answer = room.ask(key, 5, stage(state, four));
                assert_eq!(answer, over(Resource::Commands, 4, 3));
                assert_eq!(left(&mut room, key), before);
            }
            // It was not recorded either, so its identity is free.
            let three = [4, 5, 6].map(|number| bass_g2(number, 0));
            let (state, changes) = room.staged(key, 5, stage(state, three));
            let thirteenth = [
                open([fret(5)]),
                stage(state, [fret(5)]),
                propose(state, &changes),
                render(state, 1),
            ];
            let refused = over(Resource::Commands, 1, 0);
            for (number, action) in (6..).zip(thirteenth) {
                assert_eq!(room.ask(key, number, action), refused);
            }
            let last = room.work(state).changes().len() - 1;
            room.added(state, last)
        };
        // A command that ran would have used up identities.
        assert_eq!(work(true), work(false));
    }

    #[test]
    fn one_job_runs_at_a_time_and_its_frames_stay_spent() {
        let mut room = Room::new();
        let key = room.start(everything(), PLAN);
        let (state, changes) = room.staged(key, 1, open([fret(2)]));
        let first = room.dispatch(key, 2, state, 48_000);
        let running = left(&mut room, key);
        assert_eq!((running.jobs, running.frames), (0, 48_000));
        let second = render(state, 48_000);
        assert_eq!(room.ask(key, 3, second.clone()), Err(Refusal::Busy));
        // A render for the musician takes neither the slot nor the frames.
        let chosen = room.studio.select(state, &changes).unwrap();
        let sound = room.studio.sound();
        room.studio
            .audition(chosen, sound, frames(500_000))
            .unwrap();
        assert_eq!(left(&mut room, key), running);

        // Another session of the same project does not take the report.
        let mut earlier = Room::enter(Passage::new().project(), earlier_session());
        let foreign = earlier.studio.deliver(&first, Delivery::Rendered);
        assert_eq!(foreign, Err(Refusal::WrongSession));

        // The slot is free again, and nothing was waiting for it.
        room.studio.deliver(&first, Delivery::Failed).unwrap();
        assert_eq!(left(&mut room, key), Limits { jobs: 1, ..running });
        let ticket = room.dispatch(key, 3, state, 48_000);
        assert_eq!(ticket.music(), &Passage::with_fret_two().project());
        room.studio.deliver(&ticket, Delivery::Rendered).unwrap();
        // Two times 48,000 frames are the whole allowance, and no late report
        // of the failed job brings its share back.
        let late = room.studio.deliver(&first, Delivery::Rendered);
        assert_eq!(late, Err(Refusal::JobOver(first.job())));
        let refused = over(Resource::Frames, 1, 0);
        assert_eq!(room.ask(key, 4, render(state, 1)), refused);
        // A retry names the old job and starts none.
        let job = ticket.job();
        assert_eq!(room.ask(key, 3, second), Ok(Reply::Rendering { job }));
        assert_eq!(left(&mut room, key).jobs, 1);
    }

    #[test]
    fn limits_hold_at_zero_and_at_the_largest_number() {
        let mut room = Room::new();
        let mut limits = PLAN;
        limits.jobs = 2;
        let key = room.start(everything(), limits);
        let (state, _) = room.staged(key, 1, open([]));
        room.dispatch(key, 2, state, 48_000);
        // In 64 bits 48,000 and the second of these add up to 0.
        for count in [u64::MAX, u64::MAX - 47_999, 48_001] {
            let refused = over(Resource::Frames, count, 48_000);
            assert_eq!(room.ask(key, 3, render(state, count)), refused);
        }
        room.dispatch(key, 3, state, 48_000);

        // Every frame that can be counted, and a deadline that never comes.
        limits.frames = u64::MAX;
        limits.duration = Duration::MAX;
        let key = room.start(everything(), limits);
        let (state, _) = room.staged(key, 1, open([]));
        room.dispatch(key, 2, state, u64::MAX);
        let refused = over(Resource::Frames, 1, 0);
        assert_eq!(room.ask(key, 3, render(state, 1)), refused);

        // A run without a slot never renders.
        limits.jobs = 0;
        let key = room.start(everything(), limits);
        let (state, _) = room.staged(key, 1, open([]));
        assert_eq!(room.ask(key, 2, render(state, 1)), Err(Refusal::Busy));
    }

    #[test]
    fn a_request_counts_once_and_only_in_its_first_form() {
        let (mut room, key, first, changes) = Room::with_work([fret(2)]);
        let (second, _) = room.with_drive(key, 2, first);
        let (state, _) = room.staged(key, 3, stage(second, [bass_c2()]));
        let requests = [
            open([fret(2)]),
            tune(first, [add_drive(guitar())]),
            stage(second, [bass_c2()]),
            propose(state, &changes),
            render(state, 1_000),
            // The same with another detail.
            render(state, 1_001),
        ];
        let numbered = || (1..=5).zip(&requests);
        let mut ask = |number, request: &RunAction| room.ask(key, number, request.clone());
        let mut replies = || {
            numbered()
                .map(|(number, request)| ask(number, request))
                .collect::<Vec<_>>()
        };
        let first = replies();
        assert!(first.iter().all(Result::is_ok), "{first:?}");
        assert_eq!(replies(), first);
        for (number, own) in numbered() {
            let conflict = Err(Refusal::OperationConflict(operation(number)));
            for other in requests.iter().filter(|other| *other != own) {
                assert_eq!(room.ask(key, number, other.clone()), conflict);
            }
        }
        // Three batches of one command, a proposal and a render.
        let left = left(&mut room, key);
        assert_eq!((left.iterations, left.commands), (997, 995));
        assert_eq!((left.jobs, left.frames), (9, 999_000));
    }

    #[test]
    fn a_clock_that_jumps_back_gives_no_time() {
        let mut room = Room::new();
        let key = room.start(everything(), PLAN);
        room.wait(Duration::from_secs(20));
        assert_eq!(left(&mut room, key).duration, Duration::from_secs(10));
        room.clock.store(0, Ordering::Relaxed);
        assert_eq!(left(&mut room, key).duration, Duration::from_secs(10));
        // The clock started at 5 seconds, so the deadline is at 35.
        for time in [35_000_000_000, 0] {
            room.clock.store(time, Ordering::Relaxed);
            assert_eq!(room.ask(key, 1, open([])), Err(Refusal::Expired));
        }
    }
}
