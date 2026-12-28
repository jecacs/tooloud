//! Compiles the committed snapshot for the desktop's local MIDI preview.

use std::collections::HashMap;

use librecompose_playback_plan::{
    Diagnostic, Error, Hold as PlannedHold, MAX_INPUT_ENTRIES, PartRoute, PerformedNote, Route,
    ScorePlan, Slot,
};
use librecompose_project_core::{OutputFrame, PartId, Project, SampleRate, SessionId};
use serde::{Deserialize, Serialize};

use crate::CallError;
use crate::names::Table;

mod context;
mod cursor;

const MAX_HOLDS: usize = 16_384;
const MAX_BARS: usize = 4_096;
const MAX_SECONDS: u32 = 600;
const MAX_VOICES: usize = 64;
const MAX_PARTS: usize = 32;
const DEAD_STROKE_MILLISECONDS: u32 = 60;

#[derive(Debug, Deserialize)]
pub struct PreviewCall {
    pub session: String,
    pub revision: String,
    pub rate: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    session: String,
    revision: String,
    rate: u32,
    end_frame: u32,
    holds: Vec<Hold>,
    bars: Vec<Bar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<Vec<context::BarContext>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<cursor::Cursor>,
}

#[derive(Debug, PartialEq, Serialize)]
struct Hold {
    part: String,
    key: u8,
    velocity: u8,
    start: u32,
    end: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    dead: bool,
}

#[derive(Debug, PartialEq, Serialize)]
struct Bar {
    number: usize,
    start: u32,
    end: u32,
}

/// The caller checks the session and revision and supplies its live part names.
pub(crate) fn prepare(
    project: &Project,
    session_id: SessionId,
    names: &mut Table<PartId>,
    call: PreviewCall,
) -> Result<Preview, CallError> {
    let rate = SampleRate::new(call.rate)
        .ok()
        .filter(|rate| (32_000..=192_000).contains(&rate.hertz()))
        .ok_or_else(|| {
            CallError::new(
                "previewRate",
                "MIDI preview supports output rates from 32 to 192 kHz.",
            )
        })?;
    let timeline = project.timeline();
    if timeline.occurrences().len() > MAX_BARS {
        return Err(limit("4,096 performed bars"));
    }
    if project
        .media()
        .tracks()
        .iter()
        .any(|track| !track.clips().is_empty())
    {
        return Err(CallError::new(
            "previewClips",
            "MIDI preview cannot play a project containing audio clips.",
        ));
    }

    let end = timeline
        .tempo()
        .frame(timeline.end(), rate)
        .map_err(|_| timing())?;
    if end.get() > i64::from(rate.hertz() * MAX_SECONDS) {
        return Err(limit("10 minutes"));
    }
    let end_frame = frame(end)?;
    let mut parts = Vec::new();
    for (index, note) in project.describe_notes().enumerate() {
        if index == MAX_INPUT_ENTRIES {
            return Err(limit("65,536 written notes"));
        }
        if timeline.occurrences_of(note.position.measure()).len() == 0 {
            continue;
        }
        if note.sounding().is_none() {
            return Err(CallError::new(
                "previewPercussion",
                "MIDI preview cannot play unpitched percussion.",
            ));
        }
        // The core visits all notes of each part together, in score order.
        if parts.last() != Some(&note.part) {
            parts.push(note.part);
        }
        if parts.len() > MAX_PARTS {
            return Err(limit("32 sounding parts"));
        }
    }
    let routes = parts
        .into_iter()
        .zip(
            [Slot::First, Slot::Second]
                .into_iter()
                .flat_map(|slot| (0..16).map(move |channel| Route { slot, channel })),
        )
        .map(|(part, route)| PartRoute { part, route })
        .collect::<Vec<_>>();
    let plan =
        ScorePlan::compile(project, session_id, rate, &routes, &[], &[]).map_err(|error| {
            match error {
                Error::Bound(_) => CallError::new(
                    "previewLimit",
                    "The score exceeds the MIDI preview planning capacity.",
                ),
                _ => timing(),
            }
        })?;
    for diagnostic in plan.diagnostics() {
        let refusal = match diagnostic {
            Diagnostic::RepeatMarksIgnored(_) => (
                "previewRepeats",
                "MIDI preview cannot play written repeat marks.",
            ),
            Diagnostic::WrittenTemposIgnored(_) => (
                "previewTempos",
                "MIDI preview cannot play written tempo markings.",
            ),
            Diagnostic::GraceRealizationUnsupported(_) => {
                ("previewGrace", "MIDI preview cannot play grace notes.")
            }
            Diagnostic::SuppressedAttack { .. } => continue,
        };
        return Err(CallError::new(refusal.0, refusal.1));
    }
    if plan.holds().is_empty() {
        return Err(CallError::new(
            "previewEmpty",
            "There are no sounding notes to preview.",
        ));
    }
    if plan.holds().len() > MAX_HOLDS {
        return Err(limit("16,384 note holds"));
    }
    let part_by_route: HashMap<_, _> = routes
        .iter()
        .map(|binding| (binding.route, (binding.part, names.name(binding.part))))
        .collect();
    if part_by_route.len() != routes.len() {
        return Err(route_error());
    }

    // The local noise burst can finish before the score plan's musical release.
    let stroke_frames = rate.hertz() * DEAD_STROKE_MILLISECONDS / 1_000;
    let holds = plan
        .holds()
        .iter()
        .map(|hold| {
            let part = origin(hold, plan.notes(), &part_by_route)?;
            let start = frame(hold.first_frame)?;
            let end = frame(hold.end_frame)?;
            Ok(Hold {
                part: part.to_owned(),
                key: hold.key,
                velocity: hold.velocity,
                start,
                end: if hold.dead {
                    end.min(start + stroke_frames)
                } else {
                    end
                },
                dead: hold.dead,
            })
        })
        .collect::<Result<Vec<_>, CallError>>()?;
    check_polyphony(&holds)?;

    let numbers = timeline
        .measures()
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.id(), i + 1))
        .collect::<HashMap<_, _>>();
    let mut bars: Vec<Bar> = Vec::with_capacity(timeline.occurrences().len());
    for (occurrence, start) in timeline.occurrences() {
        let start = frame(timeline.tempo().frame(start, rate).map_err(|_| timing())?)?;
        if let Some(previous) = bars.last_mut() {
            previous.end = start;
        }
        bars.push(Bar {
            number: numbers[&occurrence.measure()],
            start,
            end: end_frame,
        });
    }
    if bars.iter().any(|bar| bar.start >= bar.end) {
        return Err(timing());
    }
    let context = context::build(timeline, &plan, &bars);
    let cursor = cursor::build(project, &plan, rate, &bars);

    Ok(Preview {
        session: call.session,
        revision: call.revision,
        rate: rate.hertz(),
        end_frame,
        holds,
        bars,
        context,
        cursor,
    })
}

fn origin<'a>(
    hold: &PlannedHold,
    notes: &[PerformedNote],
    parts: &'a HashMap<Route, (PartId, String)>,
) -> Result<&'a str, CallError> {
    let (part, name) = parts.get(&hold.route).ok_or_else(route_error)?;
    // Equal-pitch contributors can share a hold only within its assigned part.
    if hold.contributors.is_empty()
        || hold.contributors.iter().any(|&index| {
            notes
                .get(index)
                .is_none_or(|note| note.part != *part || note.route != hold.route)
        })
    {
        return Err(route_error());
    }
    Ok(name)
}

fn route_error() -> CallError {
    CallError::new(
        "previewRoute",
        "The performance contains an inconsistent MIDI preview route.",
    )
}

fn check_polyphony(holds: &[Hold]) -> Result<(), CallError> {
    let mut ends = holds.iter().map(|hold| hold.end).collect::<Vec<_>>();
    ends.sort_unstable();
    for (i, hold) in holds.iter().enumerate() {
        let ended = ends.partition_point(|&end| end <= hold.start);
        if i + 1 - ended > MAX_VOICES {
            return Err(limit("64 simultaneous voices"));
        }
    }
    Ok(())
}

fn frame(frame: OutputFrame) -> Result<u32, CallError> {
    u32::try_from(frame.get()).map_err(|_| timing())
}

fn timing() -> CallError {
    CallError::new(
        "previewTiming",
        "The performance timing cannot be played at this output rate.",
    )
}

fn limit(maximum: &str) -> CallError {
    CallError::new(
        "previewLimit",
        format!("MIDI preview is limited to {maximum}."),
    )
}

#[cfg(test)]
mod tests;
