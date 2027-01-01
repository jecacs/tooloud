use std::collections::{HashMap, HashSet};

use librecompose_playback_plan::{MAX_INPUT_ENTRIES, SourceRoute};
use librecompose_project_core::{NoteContent, Project, SourceId};

use super::{Compilation, FrettedTechnique, MAX_MARKERS, ScoreError, ScorePlan, Slot, Ticket};
use crate::{
    Clip, Context, Descriptor, Event, EventKind, Plan, Prepared, ProjectFrame, Recipient, Source,
    SourceFrame, VERSION,
};

pub(super) fn compile(ticket: Ticket) -> Result<Compilation, ScoreError> {
    let settings = ticket.settings;
    if settings.limits.event_capacity > MAX_MARKERS || settings.sources.len() > MAX_INPUT_ENTRIES {
        return Err(ScoreError::Capacity);
    }
    let mut raw = HashMap::with_capacity(settings.sources.len());
    let mut routes = Vec::with_capacity(settings.sources.len());
    for binding in settings.sources {
        if SourceId::new(binding.raw) != Ok(binding.source) {
            return Err(ScoreError::SourceIdentity(binding.source));
        }
        raw.insert(binding.source, binding.raw);
        routes.push(SourceRoute {
            source: binding.source,
            slot: binding.slot,
        });
    }
    let score = ScorePlan::compile(
        &ticket.project,
        ticket.session,
        settings.rate,
        &settings.parts,
        &routes,
        &settings.sustain,
    )
    .map_err(ScoreError::Plan)?;
    if score.holds().iter().any(|hold| hold.dead) {
        return Err(ScoreError::UnsupportedDeadStroke);
    }

    let end = ProjectFrame(score.end_frame().get());
    let mut contexts = Vec::with_capacity(score.contexts().len());
    for anchor in score.contexts() {
        let meter = anchor
            .meter
            .ok_or(ScoreError::Meter(anchor.occurrence.measure()))?;
        let qpm = anchor.tempo.quarters_per_minute();
        let tempo_qpm = u32::try_from(qpm.numerator())
            .ok()
            .filter(|qpm| (1..=10_000).contains(qpm))
            .filter(|_| qpm.denominator() == 1)
            .ok_or(ScoreError::Tempo(anchor.at))?;
        let at = ProjectFrame(anchor.frame.get());
        if at >= end || contexts.last().is_some_and(|prev: &Context| prev.at >= at) {
            return Err(ScoreError::CollapsedContext(anchor.at));
        }
        contexts.push(Context {
            at,
            project: at,
            quarter: anchor.at.quarters(),
            tempo_qpm,
            meter: (meter.numerator(), meter.denominator()),
            jump: false,
        });
    }

    let event_count = score
        .holds()
        .len()
        .checked_mul(2)
        .and_then(|notes| notes.checked_add(score.sustain().len()))
        .ok_or(ScoreError::Capacity)?;
    let mut events = Vec::with_capacity(event_count);
    for hold in score.holds() {
        let channel = hold.route.channel;
        let recipient = recipient(hold.route.slot);
        events.push(Event {
            at: ProjectFrame(hold.first_frame.get()),
            recipient,
            kind: EventKind::Attack {
                channel,
                key: hold.key,
            },
        });
        // The logical release remains in the score plan. At the exclusive
        // end A3's terminal reset owns the actual release.
        if hold.end_frame.get() < end.0 {
            events.push(Event {
                at: ProjectFrame(hold.end_frame.get()),
                recipient,
                kind: EventKind::Release {
                    channel,
                    key: hold.key,
                },
            });
        }
    }
    for sustain in score.sustain() {
        events.push(Event {
            at: ProjectFrame(sustain.frame.get()),
            recipient: recipient(sustain.change.route.slot),
            kind: EventKind::Sustain {
                channel: sustain.change.route.channel,
                on: sustain.change.on,
            },
        });
    }

    let mut declared = HashSet::new();
    let mut sources = Vec::new();
    let mut clips = Vec::with_capacity(score.clips().len());
    for clip in score.clips() {
        if clip.rate != score.rate() {
            return Err(ScoreError::RateConversion(clip.source));
        }
        let source = raw[&clip.source];
        let frames = clip.range.frames();
        if clip.start.get() < 0
            || clip.end.get() > end.0
            || clip.start.get().checked_add_unsigned(frames) != Some(clip.end.get())
        {
            return Err(ScoreError::ClipRange(clip.clip));
        }
        if declared.insert(source) {
            sources.push(Source {
                id: source,
                rate: clip.rate.hertz(),
                frames: clip.source_frames,
            });
        }
        clips.push(Clip {
            source,
            target: recipient(clip.slot),
            at: ProjectFrame(clip.start.get()),
            source_start: SourceFrame(clip.range.start().get()),
            frames,
        });
    }

    let prepared = Prepared::new(Plan {
        descriptor: Descriptor {
            version: VERSION,
            project: ticket.document.project,
            session: ticket.document.session,
            revision: score.revision().get(),
            epoch: settings.epoch,
            rate: score.rate().hertz(),
            plan: ticket.generation,
            graph_revision: settings.graph_revision,
            audio_revision: settings.audio_revision,
            targets: settings.targets,
            latency: settings.latency,
            sources,
        },
        config: settings.limits,
        start: ProjectFrame(0),
        end,
        contexts,
        events,
        clips,
    })
    .map_err(ScoreError::A3)?;
    Ok(Compilation {
        unsupported: unsupported_technique(&ticket.project, &score),
        score,
        prepared,
        saved: settings.saved,
    })
}

fn unsupported_technique(project: &Project, plan: &ScorePlan) -> Option<FrettedTechnique> {
    let score = project.score()?;
    let attacks = plan
        .notes()
        .iter()
        .filter_map(|note| Some((note.segments.first()?.id.note, note)));
    let performed: HashSet<_> = attacks.clone().map(|(id, _)| id).collect();
    let events = score
        .parts()
        .iter()
        .flat_map(|part| part.staves())
        .flat_map(|staff| staff.voices())
        .flat_map(|voice| voice.events());
    for event in events {
        for note in event.notes() {
            let NoteContent::Fretted(fretted) = note.content() else {
                continue;
            };
            if !performed.contains(&note.id()) {
                continue;
            }
            if fretted.bend().is_some() {
                return Some(FrettedTechnique::Bend(note.id()));
            }
            if fretted.vibrato().is_some() {
                return Some(FrettedTechnique::NoteVibrato(note.id()));
            }
            if event.tremolo_bar_vibrato().is_some() {
                return Some(FrettedTechnique::TremoloBarVibrato(event.id()));
            }
            if let Some(articulation) = fretted.articulation()
                && articulation.tremolo_interval().is_some()
            {
                return Some(FrettedTechnique::TremoloPicking {
                    note: note.id(),
                    articulation,
                });
            }
        }
    }

    if score.transitions().is_empty() {
        return None;
    }
    let outgoing: HashMap<_, _> = score
        .transitions()
        .iter()
        .map(|&transition| (transition.from(), transition))
        .collect();
    let starts: HashSet<_> = attacks.clone().map(|(id, note)| (id, note.start)).collect();
    for (id, note) in attacks {
        if let Some(transition) = outgoing.get(&id)
            && starts.contains(&(transition.to(), note.end))
        {
            return Some(FrettedTechnique::Transition(*transition));
        }
    }
    None
}

fn recipient(slot: Slot) -> Recipient {
    match slot {
        Slot::First => Recipient::First,
        Slot::Second => Recipient::Second,
    }
}
