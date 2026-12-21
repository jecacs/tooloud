//! Measures the playback list and tempo edits.
//!
//! Run it in release: `cargo run --release --example playback`.
//!
//! Each project has quarter notes on the open first string of one guitar
//! voice and 64 two-second clips on one track, half anchored at beats and half
//! at elapsed times. The form plays the measures once or twice, and the tempo
//! map has one change or a ritardando of one change per measure. The list
//! converts every note of every occurrence and both ends of every clip
//! exactly, so its time grows with the attacks and the clips. A tempo edit
//! validates the whole project, as any edit does, and builds the new map.
//! Further lines time a tempo edit on the costliest map to build, 4,096
//! changes whose exact times lie near the precision bound, adding a clip to
//! tracks of many clips, and a tempo edit in a project whose clips are all
//! linked to occurrences of a long form. Timings vary between runs and
//! machines. Compare their growth, not single values.

use std::error::Error;
use std::time::Instant;

use librecompose_project_core::{
    Action, Alteration, Anchor, Capo, Clip, ClipId, Command, CommandService, ElapsedTime, Event,
    EventId, Fingering, Fret, InstrumentAssignment, LocalOffset, Measure, MeasureId,
    MeasurePosition, Media, Note, NoteId, NoteValue, OccurrenceLink, OperationId, OrdinaryLength,
    Part, PartId, PerformancePosition, Playability, Project, ProjectId, Rational, Request,
    SampleRate, Score, SessionId, Source, SourceFrame, SourceId, SourceRange, SpelledPitch, Staff,
    StaffId, Step, StringNumber, TempoChange, TempoMap, TempoMark, Timeline, Track, TrackId, Voice,
    VoiceNumber, WrittenValue,
};

const CLIPS: u64 = 64;
const RUNS: u32 = 8;

fn main() -> Result<(), Box<dyn Error>> {
    println!(
        "| Notes | Passes | Tempo changes | Attacks | Playback list (ms) | Per entry (µs) | Tempo edit (ms) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|");
    for notes in [1_024, 4_096, 16_384] {
        for passes in [1, 2] {
            for ritardando in [false, true] {
                measure(notes, passes, ritardando)?;
            }
        }
    }
    heaviest_edit()?;
    clip_edits()
}

/// Times adding one clip to a track of 1,000, 10,000 and 30,000 clips, and a
/// tempo edit in a project of 4,000 clips, each linked to an occurrence of a
/// form that plays 64 measures 1,024 times, 65,536 entries.
fn clip_edits() -> Result<(), Box<dyn Error>> {
    let four = OrdinaryLength::new(Rational::new(4, 1)?)?;
    let source = Source::new(
        SourceId::new(0x1_0000_0000)?,
        SampleRate::new(48_000)?,
        96_000,
    )?;
    let range = SourceRange::new(SourceFrame::new(0), SourceFrame::new(96_000))?;
    let track = TrackId::new(0x2_0000_0000)?;
    let clip = |index: u64, anchor: Anchor| -> Result<Clip, Box<dyn Error>> {
        Ok(Clip::new(
            ClipId::new(0x3_0000_0000 + u128::from(index))?,
            source.id(),
            range,
            anchor,
        ))
    };
    let seconds = |value: i64| -> Result<Anchor, Box<dyn Error>> {
        Ok(Anchor::Elapsed(ElapsedTime::from_seconds(Rational::new(
            value, 1,
        )?)))
    };
    println!();
    for count in [1_000_u64, 10_000, 30_000] {
        let clips = (0..count)
            .map(|index| clip(index, seconds(i64::try_from(index)?)?))
            .collect::<Result<Vec<_>, _>>()?;
        let timeline = Timeline::new([Measure::new(MeasureId::new(1)?, four)])?;
        let media = Media::new([source], [Track::new(track, clips)?])?;
        let project = Project::with_media(ProjectId::new(1)?, timeline, None, media)?;
        let mut service = CommandService::open(project, SessionId::new(1)?);
        let started = Instant::now();
        for step in 0..RUNS {
            let request = Request {
                project: service.snapshot().id(),
                session: service.session(),
                expected: service.revision(),
                operation: OperationId::new(u128::from(step) + 1)?,
                action: Action::Edit {
                    commands: vec![Command::AddClip {
                        track,
                        source: source.id(),
                        range,
                        anchor: seconds(-1 - i64::from(step))?,
                        link: None,
                    }],
                    playability: Playability::Report,
                },
            };
            service.submit(request)?;
        }
        let edit = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);
        println!("Adding a clip to a track of {count} clips: {edit:.2} ms.");
    }

    let measures = (1..=64)
        .map(|bar| Ok(Measure::new(MeasureId::new(bar)?, four)))
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let order: Vec<MeasureId> = (0..1_024)
        .flat_map(|_| measures.iter().map(Measure::id))
        .collect();
    let timeline = Timeline::new(measures)?.with_form(order)?;
    let occurrences: Vec<_> = timeline.occurrences().collect();
    let clips = (0..4_000_u64)
        .map(|index| {
            let (occurrence, start) = occurrences[usize::try_from(index * 16)?];
            Ok(clip(index, Anchor::Beat(start))?.with_link(OccurrenceLink::new(occurrence, start)))
        })
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let media = Media::new([source], [Track::new(track, clips)?])?;
    let project = Project::with_media(ProjectId::new(1)?, timeline, None, media)?;
    let mut service = CommandService::open(project, SessionId::new(1)?);
    let started = Instant::now();
    for step in 0..RUNS {
        let request = Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(u128::from(step) + 1)?,
            action: Action::Edit {
                commands: vec![Command::SetTempo {
                    at: PerformancePosition::ORIGIN,
                    mark: TempoMark::quarter(Rational::new(100 + i64::from(step), 1)?)?,
                }],
                playability: Playability::Report,
            },
        };
        service.submit(request)?;
    }
    let edit = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);
    println!("A tempo edit with 4,000 clips linked to a form of 65,536 entries: {edit:.2} ms.");
    Ok(())
}

/// Times a tempo edit in a project without a score whose map has 4,096
/// changes: an accelerando by a hundredth of a quarter note per minute up to
/// change 620, then its tempi over again, so that most exact times stay
/// between 3,900 and 4,096 bits. The edit replaces the last change, which
/// rebuilds the whole map.
fn heaviest_edit() -> Result<(), Box<dyn Error>> {
    let changes = (0..4_096_i64)
        .map(|index| {
            Ok(TempoChange::new(
                PerformancePosition::new(Rational::new(index, 1)?),
                TempoMark::quarter(Rational::new(12_000 + index % 620, 100)?)?,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let four = OrdinaryLength::new(Rational::new(4, 1)?)?;
    let measures = (1..=1_024)
        .map(|bar| Ok(Measure::new(MeasureId::new(bar)?, four)))
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let timeline = Timeline::new(measures)?.with_tempo(TempoMap::new(changes)?);
    let project = Project::new(ProjectId::new(1)?, timeline, None)?;
    let mut service = CommandService::open(project, SessionId::new(1)?);
    let started = Instant::now();
    for step in 0..RUNS {
        let request = Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(u128::from(step) + 1)?,
            action: Action::Edit {
                commands: vec![Command::SetTempo {
                    at: PerformancePosition::new(Rational::new(4_095, 1)?),
                    mark: TempoMark::quarter(Rational::new(100 + i64::from(step), 1)?)?,
                }],
                playability: Playability::Report,
            },
        };
        service.submit(request)?;
    }
    let edit = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);
    println!();
    println!("A tempo edit on a map of 4,096 changes near the precision bound: {edit:.1} ms.");
    Ok(())
}

fn measure(notes: u64, passes: u64, ritardando: bool) -> Result<(), Box<dyn Error>> {
    let project = project(notes, passes, ritardando)?;
    let rate = SampleRate::new(48_000)?;
    let started = Instant::now();
    let mut entries = 0;
    for _ in 0..RUNS {
        entries = project.playback(rate)?.events().len();
    }
    let list = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);
    let attacks = notes * passes;

    let mut service = CommandService::open(project.clone(), SessionId::new(1)?);
    let started = Instant::now();
    for step in 0..RUNS {
        let per_minute = 100 + i64::from(step);
        let request = Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(u128::from(step) + 1)?,
            action: Action::Edit {
                commands: vec![Command::SetTempo {
                    at: PerformancePosition::ORIGIN,
                    mark: TempoMark::quarter(Rational::new(per_minute, 1)?)?,
                }],
                playability: Playability::Report,
            },
        };
        service.submit(request)?;
    }
    let edit = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);
    let changes = project.timeline().tempo().changes().len();
    println!(
        "| {notes} | {passes} | {changes} | {attacks} | {list:.2} | {:.2} | {edit:.2} |",
        list * 1e3 / entries as f64
    );
    Ok(())
}

/// One guitar voice of `notes` quarter notes in 4/4, played `passes` times,
/// with 64 clips of a two-second source.
fn project(notes: u64, passes: u64, ritardando: bool) -> Result<Project, Box<dyn Error>> {
    let bars = notes / 4;
    let four = OrdinaryLength::new(Rational::new(4, 1)?)?;
    let quarter = WrittenValue::new(NoteValue::Quarter, 0)?;
    let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
    let open = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
    let measures = (0..bars)
        .map(|bar| Ok(Measure::new(MeasureId::new(u128::from(bar) + 1)?, four)))
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let mut events = Vec::new();
    for index in 0..notes {
        let measure = measures[usize::try_from(index / 4)?].id();
        let onset = LocalOffset::new(Rational::new(i64::try_from(index % 4)?, 1)?)?;
        let id = u128::from(index) + 1;
        let note = Note::fretted(NoteId::new(id)?, e4, open);
        events.push(Event::new(
            EventId::new(id)?,
            MeasurePosition::new(measure, onset),
            quarter,
            note,
        )?);
    }
    let staff = Staff::new(
        StaffId::new(1)?,
        [Voice::new(VoiceNumber::new(1)?, events)?],
    )?;
    let part = Part::new(
        PartId::new(1)?,
        InstrumentAssignment::standard_guitar(Capo::NONE)?,
        [staff],
    )?;
    let order: Vec<MeasureId> = (0..passes)
        .flat_map(|_| measures.iter().map(Measure::id))
        .collect();
    let tempo = if ritardando {
        // One change per measure, from 180 down by one, at least 60.
        let changes = (0..bars.min(4_096)).map(|bar| {
            let per_minute = 180 - i64::try_from(bar % 120).unwrap_or(0);
            TempoMark::quarter(Rational::new(per_minute, 1).unwrap_or(Rational::ZERO)).map(|mark| {
                TempoChange::new(
                    PerformancePosition::new(
                        Rational::new(i64::try_from(bar * 4).unwrap_or(0), 1)
                            .unwrap_or(Rational::ZERO),
                    ),
                    mark,
                )
            })
        });
        TempoMap::new(changes.collect::<Result<Vec<_>, _>>()?)?
    } else {
        TempoMap::default()
    };
    let timeline = Timeline::new(measures)?.with_form(order)?.with_tempo(tempo);
    let source = SourceId::new(0x1_0000_0000)?;
    let clips = (0..CLIPS)
        .map(|index| {
            let anchor = if index % 2 == 0 {
                Anchor::Beat(PerformancePosition::new(Rational::new(
                    i64::try_from(index * 8)?,
                    1,
                )?))
            } else {
                Anchor::Elapsed(ElapsedTime::from_seconds(Rational::new(
                    i64::try_from(index * 3)?,
                    1,
                )?))
            };
            Ok(Clip::new(
                ClipId::new(0x2_0000_0000 + u128::from(index))?,
                source,
                SourceRange::new(SourceFrame::new(0), SourceFrame::new(96_000))?,
                anchor,
            ))
        })
        .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
    let media = Media::new(
        [Source::new(source, SampleRate::new(48_000)?, 96_000)?],
        [Track::new(TrackId::new(0x3_0000_0000)?, clips)?],
    )?;
    Ok(Project::with_media(
        ProjectId::new(1)?,
        timeline,
        Some(Score::new([part])?),
        media,
    )?)
}
