//! Measures proposals: building a candidate, reviewing it and approving it.
//!
//! Run it in release: `cargo run --release --example proposals`.
//!
//! The projects are those of the `command_history` example: quarter notes on
//! the open first string of standard guitars, in one voice or spread over
//! sixteen single-voice parts. Each timed proposal moves the first note of the
//! first part to another fret. A proposal builds and validates its candidate
//! as an edit would, then derives its diff and the facts it read. An approval
//! on an unchanged revision publishes that candidate. After a disjoint edit
//! in the last bar it applies the reviewed bar to the current snapshot and
//! validates the result again. The resident column reads the resident set
//! size from `/proc/self/status` on Linux, divided by the number of kept
//! proposals, and prints `n/a` elsewhere. Timings vary between runs and
//! machines. Compare their growth, not single values.

use std::error::Error;
use std::time::{Duration, Instant};

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandService, Event, EventId, Evidence, Fingering, Fret,
    InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Note,
    NoteId, NoteValue, OperationId, OrdinaryLength, Outcome, Part, PartId, Playability, Project,
    ProjectId, ProposalId, Rational, Receipt, Request, Score, SessionId, SpelledPitch, Staff,
    StaffId, Step, StringNumber, Timeline, Voice, VoiceNumber, WrittenValue,
};

/// The number of proposals timed per project and path.
const STEPS: u32 = 128;

fn main() -> Result<(), Box<dyn Error>> {
    println!(
        "| Notes | Voices | Events per voice | Propose (µs) | Review (µs) | Approve at the base (µs) | Approve after a disjoint edit (µs) | Resident growth per kept proposal (KiB) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|");
    for notes in [1_024, 4_096, 16_384] {
        for voices in [1, 16] {
            measure(notes, voices)?;
        }
    }
    Ok(())
}

/// Times the proposal paths on one project layout.
fn measure(notes: u64, voices: u64) -> Result<(), Box<dyn Error>> {
    let per_voice = notes / voices;
    let project = project(notes, voices)?;
    let mut service = CommandService::open(project.clone(), SessionId::new(1)?);
    let mut operation = 0;

    // Proposals that stay open, kept by the session.
    let resident_before = resident_bytes();
    let started = Instant::now();
    let mut kept = Vec::new();
    for step in 0..STEPS {
        let fret = 1 + u8::try_from(step % 2)?;
        kept.push(propose(&mut service, &mut operation, refret(0, fret)?)?);
    }
    let propose_time = per_step(started.elapsed());
    let retained = resident_bytes()
        .zip(resident_before)
        .map(|(after, before)| after.saturating_sub(before) as f64 / f64::from(STEPS) / 1024.0);
    let started = Instant::now();
    for &proposal in &kept {
        service.review(proposal, Evidence::ScoreOnly)?;
    }
    let review_time = per_step(started.elapsed());

    // Approval of a proposal built on the current revision.
    let mut at_base = Duration::ZERO;
    for step in 0..STEPS {
        let fret = 1 + u8::try_from(step % 2)?;
        let proposal = propose(&mut service, &mut operation, refret(0, fret)?)?;
        let review = service.review(proposal, Evidence::ScoreOnly)?;
        let started = Instant::now();
        submit(
            &mut service,
            &mut operation,
            Action::Approve { proposal, review },
        )?;
        at_base += started.elapsed();
    }

    // Approval after a disjoint edit of the last bar.
    let mut after_edit = Duration::ZERO;
    let last = per_voice - 1;
    for step in 0..STEPS {
        let fret = 1 + u8::try_from(step % 2)?;
        let proposal = propose(&mut service, &mut operation, refret(0, fret + 2)?)?;
        let review = service.review(proposal, Evidence::ScoreOnly)?;
        submit(&mut service, &mut operation, edit([refret(last, fret)?]))?;
        let started = Instant::now();
        submit(
            &mut service,
            &mut operation,
            Action::Approve { proposal, review },
        )?;
        after_edit += started.elapsed();
    }

    let retained = retained.map_or_else(|| "n/a".to_owned(), |kib| format!("{kib:.1}"));
    println!(
        "| {notes} | {voices} | {per_voice} | {propose_time:.1} | {review_time:.1} | {:.1} | {:.1} | {retained} |",
        per_step(at_base),
        per_step(after_edit)
    );
    Ok(())
}

/// Proposes one command on the current revision.
fn propose(
    service: &mut CommandService,
    operation: &mut u128,
    command: Command,
) -> Result<ProposalId, Box<dyn Error>> {
    let action = Action::Propose {
        commands: vec![command],
        playability: Playability::Report,
    };
    match submit(service, operation, action)?.outcome {
        Outcome::Proposed { proposal } => Ok(proposal),
        other => Err(format!("expected a proposal, got {other:?}").into()),
    }
}

/// Submits one request based on the current revision.
fn submit(
    service: &mut CommandService,
    operation: &mut u128,
    action: Action,
) -> Result<Receipt, Box<dyn Error>> {
    *operation += 1;
    let request = Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(*operation)?,
        action,
    };
    Ok(service.submit(request)?)
}

fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

/// Moves the `index`-th note of the first part to a fret of the first string.
fn refret(index: u64, fret: u8) -> Result<Command, Box<dyn Error>> {
    Ok(Command::ChangeFret {
        note: NoteId::new(note_value(0, index))?,
        fingering: Fingering::new(StringNumber::new(1)?, Fret::new(fret)),
        key: KeySignature::new(0)?,
    })
}

/// The identity value of the `index`-th note or event of a part.
fn note_value(part: u64, index: u64) -> u128 {
    (u128::from(part) << 32) + u128::from(index) + 1
}

fn per_step(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1e6 / f64::from(STEPS)
}

/// Builds `voices` single-voice guitar parts that share `notes` quarter
/// notes, four to a 4/4 measure.
fn project(notes: u64, voices: u64) -> Result<Project, Box<dyn Error>> {
    let bars = notes / voices / 4;
    let four_quarters = OrdinaryLength::new(Rational::new(4, 1)?)?;
    let quarter = WrittenValue::new(NoteValue::Quarter, 0)?;
    let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
    let open_first = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
    let measures = (0..bars)
        .map(|bar| {
            Ok(Measure::new(
                MeasureId::new(u128::from(bar) + 1)?,
                four_quarters,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let mut parts = Vec::new();
    for part in 0..voices {
        let mut events = Vec::new();
        for index in 0..bars * 4 {
            let measure = measures[usize::try_from(index / 4)?].id();
            let onset = LocalOffset::new(Rational::new(i64::try_from(index % 4)?, 1)?)?;
            let id = note_value(part, index);
            let note = Note::new(NoteId::new(id)?, e4, open_first);
            let position = MeasurePosition::new(measure, onset);
            events.push(Event::new(EventId::new(id)?, position, quarter, note)?);
        }
        let voice = Voice::new(VoiceNumber::new(1)?, events);
        let staff = Staff::new(StaffId::new(u128::from(part) + 1)?, [voice]);
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE)?;
        parts.push(Part::new(
            PartId::new(u128::from(part) + 1)?,
            guitar,
            [staff],
        ));
    }
    Ok(Project::new(
        ProjectId::new(1)?,
        Timeline::new(measures)?,
        Some(Score::new(parts)),
    )?)
}

/// Returns the resident set size of this process on Linux, from the
/// kibibytes that `/proc/self/status` reports, so no page size is assumed.
fn resident_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kibibytes: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kibibytes * 1024)
}
