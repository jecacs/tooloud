//! Measures describing every note of a score in one pass against one lookup
//! per note identity.
//!
//! Both loops only count the descriptions. Neither consumes the notation,
//! tablature or attack views, so the timings measure traversal and
//! description, not the cost of using the views or rendering them.
//!
//! Run in release mode from the repository root:
//!
//! ```sh
//! cargo run --release --locked --offline --example bulk_projection
//! ```
//!
//! The timings depend on the machine. The tests check the visit counts.

use std::time::{Duration, Instant};

use librecompose_project_core::{
    Alteration, Capo, Event, EventId, Fingering, Fret, InstrumentAssignment, LocalOffset, Measure,
    MeasureId, MeasurePosition, Note, NoteId, NoteValue, OrdinaryLength, Part, PartId, Project,
    ProjectId, Rational, Score, SpelledPitch, Staff, StaffId, Step, StringNumber, Timeline, Voice,
    VoiceNumber, WrittenValue,
};

type Failure = Box<dyn std::error::Error>;

/// A one-voice guitar part with `notes` quarter notes, four to a measure.
fn project_with_notes(notes: u64) -> Result<Project, Failure> {
    let four_quarters = OrdinaryLength::new(Rational::new(4, 1)?)?;
    let quarter = WrittenValue::new(NoteValue::Quarter, 0)?;
    let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
    let open_first = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
    let mut measures = Vec::new();
    let mut events = Vec::new();
    for index in 0..notes {
        let measure = MeasureId::new(u128::from(index / 4) + 1)?;
        if index % 4 == 0 {
            measures.push(Measure::new(measure, four_quarters));
        }
        let onset = LocalOffset::new(Rational::new(i64::try_from(index % 4)?, 1)?)?;
        let identity = u128::from(index) + 1;
        let note = Note::fretted(NoteId::new(identity)?, e4, open_first);
        let position = MeasurePosition::new(measure, onset);
        events.push(Event::new(
            EventId::new(identity)?,
            position,
            quarter,
            note,
        )?);
    }
    let voice = Voice::new(VoiceNumber::new(1)?, events)?;
    let staff = Staff::new(StaffId::new(1)?, [voice])?;
    let part = Part::new(
        PartId::new(1)?,
        InstrumentAssignment::standard_guitar(Capo::NONE)?,
        [staff],
    )?;
    Ok(Project::new(
        ProjectId::new(1)?,
        Timeline::new(measures)?,
        Some(Score::new([part])?),
    )?)
}

/// Runs `work` and returns how long it took and how many notes it described.
fn timed(work: impl FnOnce() -> usize) -> (Duration, usize) {
    let start = Instant::now();
    let described = work();
    (start.elapsed(), described)
}

fn main() -> Result<(), Failure> {
    println!("notes  one pass (ms)  one lookup per note (ms)");
    for notes in [1_024, 2_048, 4_096, 8_192, 16_384] {
        let project = project_with_notes(notes)?;
        let identities: Vec<_> = project.describe_notes().map(|note| note.note).collect();
        let (bulk, bulk_count) = timed(|| project.describe_notes().count());
        let (repeated, repeated_count) = timed(|| {
            identities
                .iter()
                .filter(|identity| project.describe_note(**identity).is_some())
                .count()
        });
        assert_eq!(bulk_count, identities.len());
        assert_eq!(repeated_count, identities.len());
        println!(
            "{notes:>5}  {:>13.3}  {:>24.3}",
            bulk.as_secs_f64() * 1_000.0,
            repeated.as_secs_f64() * 1_000.0
        );
    }
    Ok(())
}
