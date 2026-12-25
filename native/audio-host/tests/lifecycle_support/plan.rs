use librecompose_audio_handoff::Epoch;
use librecompose_audio_host::{
    Clip, Config, Context, Descriptor, Event, EventKind, Plan, PrepareError, ProjectFrame,
    Rational, Recipient, Source, SourceFrame, Target, VERSION,
};
use librecompose_project_core::{
    EventId, NoteId, PlaybackEvent, Project, ProjectId, SampleRate, SourceId,
};

use crate::project::{CLIP_SOURCE, EVENT, NOTE, PROJECT, SESSION, TAKE_SOURCE, quarter};

pub const EPOCH: Epoch = Epoch(9);
pub const RATE: u32 = 48_000;
pub const TARGETS: [Target; 2] = [Target { id: 21, bus: 0 }, Target { id: 22, bus: 0 }];
pub const PASS_KEY: u8 = 64;

/// Adapter for this one fixture. The stable routes and release policy come
/// from the fixture's specification alongside the public playback list.
pub fn from_project(project: &Project) -> Result<Plan, PrepareError> {
    if project.id() != ProjectId::new(PROJECT).unwrap() {
        return Err(PrepareError::Descriptor);
    }
    let rate = SampleRate::new(RATE).unwrap();
    let playback = project.playback(rate).map_err(|_| PrepareError::Capacity)?;
    if !playback.unplaced().is_empty() {
        return Err(PrepareError::Range);
    }
    let tempo = project.timeline().tempo();
    let mut contexts = Vec::new();
    for change in tempo.changes() {
        let qpm = change.mark().quarters_per_minute();
        if qpm.denominator() != 1 {
            return Err(PrepareError::Context);
        }
        let at = ProjectFrame(
            tempo
                .frame(change.at(), rate)
                .map_err(|_| PrepareError::Context)?
                .get(),
        );
        contexts.push(Context {
            at,
            project: at,
            quarter: change.at().quarters(),
            tempo_qpm: u32::try_from(qpm.numerator()).map_err(|_| PrepareError::Context)?,
            meter: (4, 4),
            jump: false,
        });
    }
    let mut events = Vec::new();
    let mut clips = Vec::new();
    for entry in playback.events() {
        match entry {
            PlaybackEvent::Attack {
                note,
                event,
                position,
                frame,
                ..
            } => {
                if *note != NoteId::new(NOTE).unwrap() || *event != EventId::new(EVENT).unwrap() {
                    return Err(PrepareError::Event);
                }
                // The controlled processor maps this known quarter-note event
                // to channel 0, key 64. Round its absolute release once.
                let release = position
                    .checked_add(Rational::new(1, 1).unwrap())
                    .ok_or(PrepareError::Range)?;
                let release = tempo
                    .frame(release, rate)
                    .map_err(|_| PrepareError::Range)?;
                events.extend([
                    Event {
                        at: ProjectFrame(frame.get()),
                        recipient: Recipient::Second,
                        kind: EventKind::Attack {
                            channel: 0,
                            key: PASS_KEY,
                        },
                    },
                    Event {
                        at: ProjectFrame(release.get()),
                        recipient: Recipient::Second,
                        kind: EventKind::Release {
                            channel: 0,
                            key: PASS_KEY,
                        },
                    },
                ]);
            }
            PlaybackEvent::Clip {
                source,
                range,
                start,
                end,
                ..
            } => {
                let (source, target) = if *source == SourceId::new(TAKE_SOURCE).unwrap() {
                    (TAKE_SOURCE, Recipient::First)
                } else if *source == SourceId::new(CLIP_SOURCE).unwrap() {
                    (CLIP_SOURCE, Recipient::Second)
                } else {
                    return Err(PrepareError::Source);
                };
                if start.get().checked_add_unsigned(range.frames()) != Some(end.get()) {
                    return Err(PrepareError::Clip);
                }
                clips.push(Clip {
                    source,
                    target,
                    at: ProjectFrame(start.get()),
                    source_start: SourceFrame(range.start().get()),
                    frames: range.frames(),
                });
            }
        }
    }
    let sources = [TAKE_SOURCE, CLIP_SOURCE]
        .map(|id| {
            let metadata = project
                .media()
                .source(SourceId::new(id).unwrap())
                .ok_or(PrepareError::Source)?;
            Ok(Source {
                id,
                rate: metadata.rate().hertz(),
                frames: metadata.frames(),
            })
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let end = tempo
        .frame(quarter(32, 1), rate)
        .map_err(|_| PrepareError::Range)?
        .get();
    let revision = project.revision().get();
    Ok(Plan {
        descriptor: Descriptor {
            version: VERSION,
            project: PROJECT,
            session: SESSION,
            revision,
            epoch: EPOCH,
            rate: RATE,
            plan: revision.checked_add(1).ok_or(PrepareError::Descriptor)?,
            graph_revision: 1,
            audio_revision: 1,
            targets: TARGETS,
            latency: 0,
            sources,
        },
        config: Config {
            capacity: 256,
            period_capacity: 600,
            event_capacity: 16,
            trace_capacity: 16_384,
        },
        start: ProjectFrame(0),
        end: ProjectFrame(end),
        contexts,
        events,
        clips,
    })
}
