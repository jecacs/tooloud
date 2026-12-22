//! “Try two endings. I want to keep just the guitar change from A. While you
//! work, I will edit the piano myself.”
//!
//! Run it offline: `cargo run --release --locked --offline --example two_endings`.
//!
//! A scripted caller stands in for an agent, and a mock worker for a renderer.
//! The clock moves only when the script says so, so every run prints the same
//! trace. Each step shows the project before and after it: the revision, the
//! number of Undo and Redo steps, and the notes that matter here.

use std::error::Error;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use librecompose_ai_studio::{
    CallerId, Delivery, Limits, MockCommand, MockDevice, MockError, Percent, Permissions, Refusal,
    Reply, RunAction, RunKey, Studio, Task, VersionState,
};
use librecompose_project_core::{
    Action, Alteration, Capo, ChangeId, Command, CommandError, CommandService, Event, EventId,
    Evidence, Fingering, Fret, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId,
    MeasurePosition, Note, NoteDescription, NoteId, NoteInput, NoteValue, OperationId,
    OrdinaryLength, Part, PartId, PerformancePosition, Playability, Project, ProjectId, ProposalId,
    Rational, Receipt, Request, Score, SessionId, SpelledPitch, Staff, StaffId, Step, StringNumber,
    Target, TempoChange, TempoMap, TempoMark, Timeline, Voice, VoiceNumber, VoiceSlot, WorkError,
    WorkScope, WrittenValue,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const GUITAR: u128 = 0x2001;
const PIANO: u128 = 0x2002;
const BASS: u128 = 0x2003;
const GUITAR_STAFF: u128 = 0x3001;
const PIANO_STAFF: u128 = 0x3002;
const BASS_STAFF: u128 = 0x3003;
const G1: u128 = 0x5001;
const C4: u128 = 0x5002;
const E4: u128 = 0x5003;

const AGENT: CallerId = CallerId::new(1);

fn main() -> Result<()> {
    let mut desk = Desk::open()?;
    desk.show("The project is open");

    println!("\n# Two endings\n");
    let key = desk.start()?;
    let view = desk.studio.caller(AGENT).read(key, None)?;
    let visible: Vec<_> = view.notes.iter().filter_map(|note| note.midi()).collect();
    println!("The caller sees the notes {visible:?} and nothing of the piano");
    let (a, from_a) = desk.open_version(key, vec![to_fret(2)?, bass_c2()?])?;
    desk.show_version("Ending A", a)?;
    let (b, from_b) = desk.open_version(key, vec![to_fret(3)?])?;
    desk.show_version("Ending B", b)?;
    desk.show_left(key)?;
    let offer = RunAction::Propose {
        from: b,
        changes: from_b,
    };
    let Reply::Proposed { proposal: whole_b } = desk.ask(key, offer)? else {
        return Err("the caller offers B as a proposal".into());
    };
    let review_b = desk.studio.review(whole_b, Evidence::ScoreOnly)?;
    desk.show("The project is untouched");

    println!("\n# The musician plays along\n");
    let manual = Command::ChangeWrittenPitch {
        note: NoteId::new(C4)?,
        written: natural(Step::D, 4)?,
        string: None,
    };
    desk.submit(Action::Edit {
        commands: vec![manual],
        playability: Playability::Report,
    })?;
    desk.show("Piano C4 becomes D4");

    println!("\n# Only the guitar change of A\n");
    let selected = desk.studio.select(a, &from_a[..1])?;
    desk.show_proposal(selected);
    let review = desk.studio.review(selected, Evidence::ScoreOnly)?;
    let approve = desk.request(Action::Approve {
        proposal: selected,
        review,
    })?;
    let first = desk.studio.submit(approve.clone())?;
    desk.show("Approved, but the reply is lost");
    let retried = desk.studio.submit(approve.clone())?;
    println!("  retry: same receipt {}", first == retried);
    desk.show("After the identical retry");
    desk.refused(
        "approve it again",
        Action::Approve {
            proposal: selected,
            review,
        },
    )?;
    desk.refused(
        "approve B, which read the old fret",
        Action::Approve {
            proposal: whole_b,
            review: review_b,
        },
    )?;

    println!("\n# Undo and Redo\n");
    let transaction = first.transaction().ok_or("the approval published")?;
    desk.submit(Action::UndoTransaction(transaction))?;
    desk.show("Undo of exactly this change");
    let late = desk.studio.submit(approve)?;
    println!("  late retry: same receipt {}", late == first);
    desk.submit(Action::Redo)?;
    desk.show("Redo");

    println!("\n# Sound to choose from\n");
    let part = PartId::new(GUITAR)?;
    let device = MockDevice::Drive;
    let amount = Percent::new(40).ok_or("40 percent")?;
    let commands = vec![
        MockCommand::Add { part, device },
        MockCommand::Set {
            part,
            device,
            amount,
        },
    ];
    let Reply::Tuned { state, changes } = desk.ask(key, RunAction::Tune { on: a, commands })?
    else {
        return Err("the caller changes the mock sound".into());
    };
    match desk.studio.select_sound(state, &changes[1..]) {
        Err(refusal) => println!("  only the amount: {}", kind(&refusal)),
        Ok(_) => return Err("the amount needs its device".into()),
    }
    let sound = desk.studio.select_sound(state, &changes)?;
    let units = desk.studio.rack(sound).map_or(0, |rack| rack.units().len());
    println!("  device and amount: {units} device to hear, none published");
    desk.show_left(key)?;

    println!("\n# Cancel while a job runs\n");
    let render = |frames| -> Result<RunAction> {
        Ok(RunAction::Render {
            of: state,
            frames: NonZeroU64::new(frames).ok_or("some frames")?,
        })
    };
    let Reply::Rendering { job } = desk.ask(key, render(48_000)?)? else {
        return Err("the job starts".into());
    };
    let ticket = desk.studio.ticket(job).ok_or("the job runs")?;
    desk.refused_run("a second job", key, render(48_000)?)?;
    desk.studio.cancel(key.run)?;
    println!("  cancelled: the worker sees stop {}", ticket.is_stopped());
    match desk.studio.deliver(&ticket, Delivery::Rendered) {
        Err(refusal) => println!("  its late result: {}", kind(&refusal)),
        Ok(()) => return Err("a cancelled run takes no result".into()),
    }
    desk.refused_run("another ending", key, open(vec![to_fret(5)?]))?;
    desk.show_version("Ending A is still there to look at", state)?;
    desk.show_left(key)?;
    desk.show("What was approved stays");

    println!("\n# The deadline\n");
    let key = desk.start()?;
    let (late, changes) = desk.open_version(key, vec![to_fret(5)?])?;
    let proposal = desk.studio.select(late, &changes)?;
    let review = desk.studio.review(proposal, Evidence::ScoreOnly)?;
    desk.clock.fetch_add(30_000, Ordering::Relaxed);
    desk.refused(
        "approve 30 s after the start",
        Action::Approve { proposal, review },
    )?;
    println!("  run: {:?}", desk.studio.status(key.run)?.state);
    desk.show("Nothing was published");
    Ok(())
}

/// The musician's side, a clock the script moves, and the scripted caller.
struct Desk {
    studio: Studio,
    /// Milliseconds.
    clock: Arc<AtomicU64>,
    operations: u128,
}

impl Desk {
    fn open() -> Result<Self> {
        let clock = Arc::new(AtomicU64::new(0));
        let shown = Arc::clone(&clock);
        let service = CommandService::open(passage()?, SessionId::new(1)?);
        Ok(Self {
            studio: Studio::new(service, move || {
                Duration::from_millis(shown.load(Ordering::Relaxed))
            }),
            clock,
            operations: 0,
        })
    }

    /// Starts a run with every right on the guitar in bar 1 and the bass in
    /// bar 3, and none on the piano.
    fn start(&mut self) -> Result<RunKey> {
        let bars = |part, number| -> Result<Target> {
            Ok(Target::Measures {
                part: PartId::new(part)?,
                measures: vec![bar(number)?],
            })
        };
        let music = vec![bars(GUITAR, 1)?, bars(BASS, 3)?];
        let limits = Limits {
            duration: Duration::from_secs(30),
            iterations: 3,
            commands: 12,
            jobs: 1,
            frames: 96_000,
        };
        let key = self.studio.start(&Task {
            caller: AGENT,
            permissions: Permissions {
                music: WorkScope {
                    read: music.clone(),
                    edit: music,
                },
                tune: vec![PartId::new(GUITAR)?],
                propose: true,
                render: true,
            },
            limits,
        })?;
        self.show_left(key)?;
        Ok(key)
    }

    fn operation(&mut self) -> Result<OperationId> {
        self.operations += 1;
        Ok(OperationId::new(self.operations)?)
    }

    fn request(&mut self, action: Action) -> Result<Request> {
        Ok(Request {
            project: self.studio.service().snapshot().id(),
            session: self.studio.service().session(),
            expected: self.studio.service().revision(),
            operation: self.operation()?,
            action,
        })
    }

    fn submit(&mut self, action: Action) -> Result<Receipt> {
        let request = self.request(action)?;
        Ok(self.studio.submit(request)?)
    }

    fn ask(&mut self, key: RunKey, action: RunAction) -> Result<Reply> {
        let operation = self.operation()?;
        Ok(self.studio.caller(AGENT).submit(key, operation, action)?)
    }

    fn open_version(
        &mut self,
        key: RunKey,
        commands: Vec<Command>,
    ) -> Result<(VersionState, Vec<ChangeId>)> {
        match self.ask(key, open(commands))? {
            Reply::Staged { state, changes } => {
                Ok((state, changes.iter().map(|change| change.id).collect()))
            }
            other => Err(format!("expected a stage, got {other:?}").into()),
        }
    }

    /// Prints that the project refuses a request and stays as it is.
    fn refused(&mut self, what: &str, action: Action) -> Result<()> {
        let before = self.studio.service().snapshot().clone();
        let request = self.request(action)?;
        let refusal = match self.studio.submit(request) {
            Err(error) => error,
            Ok(receipt) => return Err(format!("{what} succeeded: {receipt:?}").into()),
        };
        let same = self.studio.service().snapshot() == &before;
        let reason = kind(&Refusal::from(refusal));
        println!("  {what}: {reason}, project unchanged {same}");
        Ok(())
    }

    /// Prints that the run refuses a request of its caller.
    fn refused_run(&mut self, what: &str, key: RunKey, action: RunAction) -> Result<()> {
        let operation = self.operation()?;
        match self.studio.caller(AGENT).submit(key, operation, action) {
            Err(refusal) => println!("  {what}: {}", kind(&refusal)),
            Ok(reply) => return Err(format!("{what} succeeded: {reply:?}").into()),
        }
        Ok(())
    }

    /// Prints the state of the project.
    fn show(&self, step: &str) {
        let service = self.studio.service();
        println!(
            "{step}\n  project r{}, undo {}, redo {}: {}",
            service.revision().get(),
            service.undo_stack().len(),
            service.redo_stack().len(),
            music(service.snapshot())
        );
    }

    fn show_version(&self, step: &str, state: VersionState) -> Result<()> {
        let work = self.studio.service().work(state.version);
        let work = work.ok_or("the version is kept")?;
        println!(
            "{step}\n  version w{} on r{}, changes {}: {}",
            work.revision().get(),
            work.base().revision().get(),
            work.changes().len(),
            music(work.candidate())
        );
        Ok(())
    }

    fn show_proposal(&self, proposal: ProposalId) {
        let Some(proposal) = self.studio.service().proposal(proposal) else {
            return;
        };
        println!("Proposal on r{}", proposal.base().get());
        let midi = |note: &Option<NoteDescription>| {
            let midi = note.as_ref().and_then(NoteDescription::midi);
            midi.map_or("none".to_owned(), |midi| midi.to_string())
        };
        for change in proposal.notes() {
            let (before, after) = (midi(&change.before), midi(&change.after));
            println!("  one note changes: MIDI {before} to {after}");
        }
        if let Some(result) = proposal.candidate() {
            println!("  exact result: {}", music(result));
        }
    }

    fn show_left(&mut self, key: RunKey) -> Result<()> {
        let status = self.studio.status(key.run)?;
        let left = status.left;
        println!(
            "Run {:?}\n  left: iterations {}, commands {}, jobs {}, frames {}, seconds {}",
            status.state,
            left.iterations,
            left.commands,
            left.jobs,
            left.frames,
            left.duration.as_secs()
        );
        Ok(())
    }
}

/// Names a refusal without the identities in it, which mean nothing here.
fn kind(refusal: &Refusal) -> String {
    let name = match refusal {
        Refusal::Project(WorkError::Command(reason)) => match **reason {
            CommandError::ProposalConsumed { .. } => "ProposalConsumed",
            CommandError::StaleProposal { .. } => "StaleProposal",
            CommandError::GrantRevoked(_) => "GrantRevoked",
            _ => return format!("{reason:?}"),
        },
        Refusal::Sound(MockError::MissingPrerequisite { .. }) => "MissingPrerequisite",
        _ => return format!("{refusal:?}"),
    };
    name.to_owned()
}

/// Describes the notes this example is about.
fn music(project: &Project) -> String {
    let note = |id: u128| {
        let id = NoteId::new(id).ok()?;
        project.describe_note(id)
    };
    let fret = note(G1).and_then(|g1| g1.tablature().map(|tab| tab.fingering.fret().get()));
    let midi = |id| note(id).and_then(|note| note.midi());
    let slot = |staff| {
        Some(VoiceSlot::new(
            StaffId::new(staff).ok()?,
            VoiceNumber::new(1).ok()?,
        ))
    };
    let bass = slot(BASS_STAFF).and_then(|slot| project.score()?.voice(slot));
    let bass: Vec<_> = bass
        .iter()
        .flat_map(|voice| voice.events())
        .flat_map(|event| event.notes())
        .filter_map(|note| project.describe_note(note.id())?.midi())
        .collect();
    let some = |value: Option<u8>| value.map_or("none".to_owned(), |value| value.to_string());
    format!(
        "guitar fret {} (MIDI {}), piano {} {}, bass {bass:?}",
        some(fret),
        some(midi(G1)),
        some(midi(C4)),
        some(midi(E4)),
    )
}

fn open(commands: Vec<Command>) -> RunAction {
    RunAction::Open {
        playability: Playability::Require,
        commands,
    }
}

/// Moves `g1` along the first string.
fn to_fret(fret: u8) -> Result<Command> {
    Ok(Command::ChangeFret {
        note: NoteId::new(G1)?,
        fingering: Fingering::new(StringNumber::new(1)?, Fret::new(fret)),
        key: KeySignature::new(1)?,
    })
}

/// Adds C2 on the third string of the bass at the start of bar 3.
fn bass_c2() -> Result<Command> {
    Ok(Command::InsertNote {
        voice: VoiceSlot::new(StaffId::new(BASS_STAFF)?, VoiceNumber::new(1)?),
        position: start_of(3)?,
        value: WrittenValue::new(NoteValue::Quarter, 0)?,
        input: NoteInput::Fret {
            fingering: Fingering::new(StringNumber::new(3)?, Fret::new(3)),
            key: KeySignature::new(1)?,
        },
    })
}

fn bar(number: u128) -> Result<MeasureId> {
    Ok(MeasureId::new(0x1000 + number)?)
}

fn start_of(number: u128) -> Result<MeasurePosition> {
    Ok(MeasurePosition::new(bar(number)?, LocalOffset::ZERO))
}

fn natural(step: Step, octave: i8) -> Result<SpelledPitch> {
    Ok(SpelledPitch::new(step, Alteration::Natural, octave)?)
}

/// Eight bars of 4/4 at 120, and at 96 from bar 5: one open guitar string in
/// bar 1, a piano chord in bar 2 and an empty bass.
fn passage() -> Result<Project> {
    let four = OrdinaryLength::new(Rational::new(4, 1)?)?;
    let bars: Vec<_> = (1..=8)
        .map(|number| Ok(Measure::new(bar(number)?, four)))
        .collect::<Result<_>>()?;
    let mark = |per_minute| -> Result<TempoMark> {
        Ok(TempoMark::quarter(Rational::new(per_minute, 1)?)?)
    };
    let bar_five = PerformancePosition::new(Rational::new(16, 1)?);
    let tempo = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, mark(120)?),
        TempoChange::new(bar_five, mark(96)?),
    ])?;
    let timeline = Timeline::new(bars)?.with_tempo(tempo);

    let open_first_string = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
    let g1 = Event::new(
        EventId::new(0x4001)?,
        start_of(1)?,
        WrittenValue::new(NoteValue::Quarter, 0)?,
        Note::fretted(NoteId::new(G1)?, natural(Step::E, 4)?, open_first_string),
    )?;
    let chord = Event::chord(
        EventId::new(0x4002)?,
        start_of(2)?,
        WrittenValue::new(NoteValue::Half, 0)?,
        [
            Note::pitched(NoteId::new(C4)?, natural(Step::C, 4)?),
            Note::pitched(NoteId::new(E4)?, natural(Step::E, 4)?),
        ],
    )?;
    let part = |id, instrument, staff, events: Vec<Event>| -> Result<Part> {
        let voice = Voice::new(VoiceNumber::new(1)?, events)?;
        let staff = Staff::new(StaffId::new(staff)?, [voice])?;
        Ok(Part::new(PartId::new(id)?, instrument, [staff])?)
    };
    let guitar = InstrumentAssignment::standard_guitar(Capo::NONE)?;
    let bass = InstrumentAssignment::standard_bass(Capo::NONE)?;
    let score = Score::new([
        part(GUITAR, guitar, GUITAR_STAFF, vec![g1])?,
        part(
            PIANO,
            InstrumentAssignment::piano(),
            PIANO_STAFF,
            vec![chord],
        )?,
        part(BASS, bass, BASS_STAFF, vec![])?,
    ])?;
    Ok(Project::new(
        ProjectId::new(0x7001)?,
        timeline,
        Some(score),
    )?)
}
