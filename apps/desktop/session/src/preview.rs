//! Compiles the committed snapshot for the desktop's local MIDI preview.

use std::borrow::Cow;
use std::collections::HashMap;

use librecompose_playback_plan::{
    Diagnostic, Error, Hold as PlannedHold, PartRoute, PerformedNote, Route, ScorePlan, Slot,
};
use librecompose_project_core::{OutputFrame, PartId, Project, SampleRate, SessionId};
use serde::{Deserialize, Serialize};

use crate::CallError;
use crate::names::Table;
use crate::protocol::{Bend, Vibrato};

mod beats;
mod context;
mod cursor;
mod expressions;
mod practice;
mod timing;
mod transitions;

use practice::{Practice, PracticeRequest};
use timing::Timing;

const MAX_HOLDS: usize = 16_384;
const MAX_BARS: usize = 4_096;
const MAX_SECONDS: u32 = 600;
const MAX_VOICES: usize = 64;
const MAX_PARTS: usize = 32;
const DEAD_STROKE_MILLISECONDS: u32 = 60;

// Compact success envelope, including separators. A part name has at most
// 79 ASCII bytes (UUID, session prefix, two decimal indexes and a kind).
// Frames have nine digits, authored quarter rates 40 characters and local
// positions 41. A finite JSON float uses at most 24 bytes. A phase token has
// at most 16 digits. Header room covers the bounded session/revision names,
// both wrappers and all array fields. A hold with both optional `slight`
// fields is the largest at 198 bytes including its separator. A hold with a
// Legato slide and a five-digit target is 197 bytes with its separator.
// An independent bend with four maximal points takes 191 bytes.
// Transitions exclude vibrato and Dead. Four nine-digit frames, three inner
// commas, brackets and an outer separator cost 42 bytes per performed bar.
// Optional beat counts add a digit and a separator per performed bar, plus
// 16 bytes for their key, colon, brackets and outer separator.
// Four sixteen-digit phase tokens cost 70 bytes per selected loop bar.
// Each list has a construction bound.
const _: () = assert!(
    1 // terminal LF
        + 2_048
        + 198 * MAX_HOLDS
        + (51 + 44 + 3) * MAX_BARS
        + 55 * context::MAX_CUTS
        + 81 * cursor::MAX_PAIRS
        + 36 * MAX_HOLDS
        + 17 * (practice::MAX_LOOP_BARS + 1 + context::MAX_CUTS + cursor::MAX_PAIRS)
        + 6 * practice::MAX_LOOP_BARS
        + 42 * MAX_BARS
        + (2 * MAX_BARS + 16)
        + 70 * practice::MAX_LOOP_BARS
        < 8 * 1024 * 1024
);

#[derive(Debug)]
pub struct PreviewCall {
    pub session: String,
    pub revision: String,
    pub rate: u32,
    /// Optional captured practice scope. Omit for ordinary playback through the performed form.
    pub practice: Option<PracticeRequest>,
}

impl<'de> Deserialize<'de> for PreviewCall {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename = "PreviewCall")]
        struct Wire {
            session: String,
            revision: String,
            rate: u32,
            #[serde(default, deserialize_with = "practice::present")]
            practice: Option<PracticeRequest>,
            #[serde(rename = "click", default, deserialize_with = "misplaced_click_field")]
            _click: (),
            #[serde(rename = "beats", default, deserialize_with = "misplaced_click_field")]
            _beats: (),
            #[serde(rename = "beatCounts", default, deserialize_with = "reply_only_counts")]
            _beat_counts: (),
        }

        let Wire {
            session,
            revision,
            rate,
            practice,
            ..
        } = Wire::deserialize(deserializer)?;
        Ok(Self {
            session,
            revision,
            rate,
            practice,
        })
    }
}

fn misplaced_click_field<'de, D: serde::Deserializer<'de>>(_: D) -> Result<(), D::Error> {
    Err(serde::de::Error::custom(
        "Preview click data belongs inside practice.",
    ))
}

fn reply_only_counts<'de, D: serde::Deserializer<'de>>(_: D) -> Result<(), D::Error> {
    Err(serde::de::Error::custom(
        "Preview beat counts appear only in replies.",
    ))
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
    #[serde(skip_serializing_if = "Option::is_none")]
    practice: Option<Practice>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Hold {
    part: String,
    key: u8,
    velocity: u8,
    start: u32,
    end: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    dead: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    vibrato: Option<Vibrato>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tremolo_bar_vibrato: Option<Vibrato>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bend: Option<Bend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transition: Option<transitions::Transition>,
}

impl Hold {
    fn has_expression(&self) -> bool {
        self.vibrato.is_some() || self.tremolo_bar_vibrato.is_some() || self.bend.is_some()
    }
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
    if let Some(practice) = call.practice {
        practice.validate()?;
    }
    let percent = call.practice.map_or(100, PracticeRequest::percent);
    let timeline = project.timeline();
    let placement = Timing::new(timeline.tempo(), rate, percent)?;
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

    let end = placement.output_frame(timeline.end())?;
    if end.get() > i64::from(rate.hertz()) * i64::from(MAX_SECONDS) {
        return Err(limit("10 minutes"));
    }
    let end_frame = frame(end)?;
    let (parts, written_expressions) = expressions::inputs(project)?;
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
    // The shared plan uses the explicit performed order. Only the desktop
    // preview can accept these signs after checking they describe that order.
    let verified_repeats = !timeline.repeat_markers().is_empty()
        && timeline
            .repeat_sections()
            .is_some_and(|sections| !sections.is_empty())
        && crate::repeats::eligible(project);
    for diagnostic in plan.diagnostics() {
        let refusal = match diagnostic {
            Diagnostic::RepeatMarksIgnored(_) if verified_repeats => continue,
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
    let performed_expressions = expressions::performed(plan.notes(), &written_expressions)?;
    let transitions = transitions::Endpoints::new(project, verified_repeats)?;
    let planned = if performed_expressions.is_none() && transitions.is_empty() {
        Cow::Borrowed(plan.holds())
    } else {
        Cow::Owned(plan.holds_with_independent_attacks(|index| {
            performed_expressions
                .as_ref()
                .and_then(|gestures| gestures.get(index))
                .is_some_and(|gesture| !gesture.is_plain())
                || plan
                    .notes()
                    .get(index)
                    .is_some_and(|note| transitions.contains(note))
        }))
    };
    if planned.is_empty() {
        return Err(CallError::new(
            "previewEmpty",
            "There are no sounding notes to preview.",
        ));
    }
    if planned.len() > MAX_HOLDS {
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
    let mut holds = planned
        .iter()
        .map(|hold| {
            let part = origin(hold, plan.notes(), &part_by_route)?;
            let gesture = performed_expressions
                .as_ref()
                .and_then(|gestures| gestures.get(*hold.contributors.first()?))
                .copied()
                .unwrap_or_default();
            let start = placement.planned(hold.start, hold.first_frame)?;
            let end = placement.planned(hold.end, hold.end_frame)?;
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
                vibrato: gesture.note,
                tremolo_bar_vibrato: gesture.bar,
                bend: gesture.bend,
                transition: None,
            })
        })
        .collect::<Result<Vec<_>, CallError>>()?;
    transitions.apply(timeline, plan.notes(), &planned, &mut holds)?;

    let numbers = timeline
        .measures()
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.id(), i + 1))
        .collect::<HashMap<_, _>>();
    let mut positions = Vec::with_capacity(timeline.occurrences().len() + 1);
    let mut bars: Vec<Bar> = Vec::with_capacity(timeline.occurrences().len());
    for (occurrence, at) in timeline.occurrences() {
        let start = placement.at(at)?;
        positions.push(at);
        if let Some(previous) = bars.last_mut() {
            previous.end = start;
        }
        bars.push(Bar {
            number: numbers[&occurrence.measure()],
            start,
            end: end_frame,
        });
    }
    positions.push(timeline.end());
    verify_frames(&holds, &bars, end_frame)?;
    let peak = peak(&holds)?;
    let (mut practice, clock) = match call.practice {
        Some(request) => {
            let (practice, clock) = practice::project(
                request,
                practice::Input {
                    timing: &placement,
                    positions: &positions,
                    bars: &bars,
                    planned: &planned,
                    holds: &holds,
                    stroke_frames,
                    peak,
                },
            )?;
            (Some(practice), clock)
        }
        None => (None, None),
    };
    let display = timing::Display {
        timing: &placement,
        positions: &positions,
        bars: &bars,
        clock: clock.as_ref(),
    };
    if let Some(practice) = practice.as_mut() {
        practice.project_beats(timeline, &display)?;
    }
    let (context, context_phase) = context::build(timeline, &plan, &display).unzip();
    let (cursor, cursor_phase) = cursor::build(project, &plan, &display).unzip();
    if let Some(phase) = practice
        .as_mut()
        .and_then(|practice| practice.phase.as_mut())
    {
        phase.context = context_phase;
        phase.cursor = cursor_phase;
    }

    Ok(Preview {
        session: call.session,
        revision: call.revision,
        rate: rate.hertz(),
        end_frame,
        holds,
        bars,
        context,
        cursor,
        practice,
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

fn verify_frames(holds: &[Hold], bars: &[Bar], end: u32) -> Result<(), CallError> {
    let mut previous = 0;
    for hold in holds {
        if hold.start < previous || hold.start >= hold.end || hold.end > end {
            return Err(timing());
        }
        previous = hold.start;
    }
    previous = 0;
    for bar in bars {
        if bar.start != previous
            || bar.start >= bar.end
            || bar.end > end
            || !(1..=practice::MAX_BAR_NUMBER).contains(&bar.number)
        {
            return Err(timing());
        }
        previous = bar.end;
    }
    if previous != end {
        return Err(timing());
    }
    Ok(())
}

fn peak(holds: &[Hold]) -> Result<usize, CallError> {
    let mut ends = holds.iter().map(|hold| hold.end).collect::<Vec<_>>();
    ends.sort_unstable();
    let mut peak = 0;
    let mut released = 0;
    for (i, hold) in holds.iter().enumerate() {
        while ends.get(released).is_some_and(|&end| end <= hold.start) {
            released += 1;
        }
        peak = peak.max(i + 1 - released);
    }
    if peak > MAX_VOICES {
        return Err(limit("64 simultaneous voices"));
    }
    Ok(peak)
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
