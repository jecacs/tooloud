//! Places independent attacks and their exact local preview strokes.

use std::collections::HashMap;

use librecompose_playback_plan::{Hold as PlannedHold, PerformedNote, Route};
use librecompose_project_core::{PartId, PerformancePosition};

use super::expressions::Expression;
use super::practice::short_hold;
use super::{CallError, Hold, MAX_HOLDS, Timing, limit, route_error, timing};

pub(super) struct Projected {
    pub(super) start: PerformancePosition,
    pub(super) end: PerformancePosition,
    pub(super) contributor: Option<usize>,
    pub(super) technique: bool,
    pub(super) hold: Hold,
}

impl Projected {
    pub(super) fn requires_exact_timing(&self) -> bool {
        self.technique || self.hold.has_expression() || self.hold.transition.is_some()
    }
}

pub(super) fn project(
    placement: &Timing<'_>,
    planned: &[PlannedHold],
    notes: &[PerformedNote],
    expressions: &[Expression],
    parts: &HashMap<Route, (PartId, String)>,
    stroke_frames: u32,
) -> Result<Vec<Projected>, CallError> {
    let mut result = Vec::with_capacity(planned.len());
    let mut subdivided = false;
    for plan in planned {
        let part = origin(plan, notes, parts)?;
        let contributor = match plan.contributors.as_slice() {
            [index] => Some(*index),
            _ => None,
        };
        let expression = expressions
            .get(plan.contributors[0])
            .copied()
            .unwrap_or_default();
        let marked = expression.technique.is_some();
        if marked
            && (contributor.is_none()
                || plan.dead
                || expression.note.is_some()
                || expression.bar.is_some()
                || expression.bend.is_some())
        {
            return Err(timing());
        }
        let harmonic = expression.technique.is_some_and(|kind| kind.is_harmonic());
        let interval = expression
            .technique
            .and_then(|kind| kind.tremolo_interval());
        subdivided |= interval.is_some();
        let mut start = plan.start;
        let mut first_frame = placement.planned(start, plan.first_frame)?;
        let release_frame = placement.planned(plan.end, plan.end_frame)?;
        loop {
            if result.len() == MAX_HOLDS {
                return Err(limit("16,384 note holds"));
            }
            let end = match interval {
                Some(interval) => start
                    .checked_add(interval)
                    .ok_or_else(timing)?
                    .min(plan.end),
                None => plan.end,
            };
            let end_frame = if plan.dead {
                release_frame.min(first_frame + stroke_frames)
            } else if end == plan.end {
                release_frame
            } else {
                placement.at(end)?
            };
            if marked && end_frame.saturating_sub(first_frame) < 2 {
                return Err(short_hold());
            }
            result.push(Projected {
                start,
                end,
                contributor,
                technique: marked,
                hold: Hold {
                    part: part.to_owned(),
                    key: plan.key,
                    velocity: plan.velocity,
                    start: first_frame,
                    end: end_frame,
                    dead: plan.dead,
                    harmonic,
                    vibrato: expression.note,
                    tremolo_bar_vibrato: expression.bar,
                    bend: expression.bend,
                    transition: None,
                },
            });
            if end == plan.end {
                break;
            }
            start = end;
            first_frame = end_frame;
        }
    }
    // Keep source order at equal positions. Only subdivisions can introduce
    // later attacks into an otherwise sorted plan.
    if subdivided {
        result.sort_by_key(|placed| placed.start);
    }
    Ok(result)
}

pub(super) fn origin<'a>(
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
