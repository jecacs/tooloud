//! Measures committed edits, Undo and Redo, and the memory that history keeps.
//!
//! Run it in release: `cargo run --release --example command_history`.
//!
//! Each project has quarter notes on the open first string of standard
//! guitars, spread over one or sixteen single-voice parts. A commit copies the
//! edited voice's list of events and shares every other branch, then validates
//! the whole candidate, so the time of an edit grows with the score and the
//! memory kept per Undo step grows with the edited voice. The validation
//! column times [`Project::new`] on the unchanged score alone, for
//! comparison. The voice copy column is the size of the edited voice's event
//! list. The resident column reads the resident set size from
//! `/proc/self/status` on Linux, divided by the number of retained steps, and
//! prints `n/a` elsewhere. The allocator reuses freed memory, so it is only a
//! rough check of the copy. Timings vary between runs and machines. Compare
//! their growth, not single values.

use std::error::Error;
use std::time::Instant;

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandService, Event, EventId, Fingering, Fret,
    InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Note,
    NoteId, NoteValue, OperationId, OrdinaryLength, Part, PartId, Playability, Project, ProjectId,
    Rational, Request, Score, SessionId, SpelledPitch, Staff, StaffId, Step, StringNumber,
    Timeline, Voice, VoiceNumber, WrittenValue,
};

/// The number of single edits, Undo and Redo steps timed per project.
const STEPS: u64 = 256;
/// The number of commands in the timed batch.
const BATCH: u64 = 64;

fn main() -> Result<(), Box<dyn Error>> {
    println!(
        "An event takes {} bytes and a note {} bytes.",
        size_of::<Event>(),
        size_of::<Note>()
    );
    println!(
        "| Notes | Voices | Events per voice | Validation (µs) | One edit (µs) | {BATCH}-command batch (µs) | Undo (µs) | Redo (µs) | Voice copy per step (KiB) | Resident growth per step (KiB) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for notes in [1_024, 4_096, 16_384] {
        for voices in [1, 16] {
            measure(notes, voices)?;
        }
    }
    Ok(())
}

/// Times edits, a batch, Undo and Redo on one project layout.
fn measure(notes: u64, voices: u64) -> Result<(), Box<dyn Error>> {
    let per_voice = notes / voices;
    let project = project(notes, voices)?;

    let started = Instant::now();
    for _ in 0..STEPS {
        Project::new(
            project.id(),
            project.timeline().clone(),
            project.score().cloned(),
        )?;
    }
    let validation_time = per_step(started);

    let mut service = CommandService::open(project.clone(), SessionId::new(1)?);
    let mut operation = 0;
    let resident_before = resident_bytes();
    let started = Instant::now();
    for step in 0..STEPS {
        // Each pass over the voice alternates frets 1 and 2, so every edit
        // changes the music.
        let fret = 1 + u8::try_from(step / per_voice % 2)?;
        let change = refret(step % per_voice, fret)?;
        submit(&mut service, &mut operation, edit([change]))?;
    }
    let edit_time = per_step(started);
    let retained = resident_bytes()
        .zip(resident_before)
        .map(|(after, before)| after.saturating_sub(before) as f64 / STEPS as f64 / 1024.0);

    let started = Instant::now();
    for _ in 0..STEPS {
        submit(&mut service, &mut operation, Action::Undo)?;
    }
    let undo_time = per_step(started);
    let started = Instant::now();
    for _ in 0..STEPS {
        submit(&mut service, &mut operation, Action::Redo)?;
    }
    let redo_time = per_step(started);

    let mut fresh = CommandService::open(project, SessionId::new(2)?);
    let batch = (0..BATCH)
        .map(|step| refret(step % per_voice, 1 + u8::try_from(step / per_voice % 2)?))
        .collect::<Result<Vec<_>, _>>()?;
    let started = Instant::now();
    submit(&mut fresh, &mut operation, edit(batch))?;
    let batch_time = started.elapsed().as_secs_f64() * 1e6;

    let retained = retained.map_or_else(|| "n/a".to_owned(), |kib| format!("{kib:.1}"));
    let copied = (per_voice as f64) * (size_of::<Event>() as f64) / 1024.0;
    println!(
        "| {notes} | {voices} | {per_voice} | {validation_time:.1} | {edit_time:.1} | {batch_time:.1} | {undo_time:.1} | {redo_time:.1} | {copied:.1} | {retained} |"
    );
    Ok(())
}

/// Submits one request based on the current revision.
fn submit(
    service: &mut CommandService,
    operation: &mut u128,
    action: Action,
) -> Result<(), Box<dyn Error>> {
    *operation += 1;
    let request = Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(*operation)?,
        action,
    };
    service.submit(request)?;
    Ok(())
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

fn per_step(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1e6 / STEPS as f64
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
            let note = Note::fretted(NoteId::new(id)?, e4, open_first);
            let position = MeasurePosition::new(measure, onset);
            events.push(Event::new(EventId::new(id)?, position, quarter, note)?);
        }
        let voice = Voice::new(VoiceNumber::new(1)?, events)?;
        let staff = Staff::new(StaffId::new(u128::from(part) + 1)?, [voice])?;
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE)?;
        parts.push(Part::new(
            PartId::new(u128::from(part) + 1)?,
            guitar,
            [staff],
        )?);
    }
    Ok(Project::new(
        ProjectId::new(1)?,
        Timeline::new(measures)?,
        Some(Score::new(parts)?),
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
