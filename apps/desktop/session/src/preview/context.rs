//! Optional meter and exact quarter rate on the preview's performed frame axis.

use librecompose_playback_plan::ScorePlan;
use librecompose_project_core::{TempoMap, Timeline};
use serde::Serialize;

use super::{Bar, MAX_BARS, frame};
use crate::protocol::Meter;

const MAX_CUTS: usize = MAX_BARS + TempoMap::MAX_CHANGES;

#[derive(Debug, Serialize)]
pub(super) struct BarContext {
    meter: Option<Meter>,
    cuts: Vec<(u32, String)>,
}

pub(super) fn build(
    timeline: &Timeline,
    plan: &ScorePlan,
    bars: &[Bar],
) -> Option<Vec<BarContext>> {
    let occurrences = timeline.occurrences();
    let contexts = plan.contexts();
    if bars.len() != occurrences.len()
        || bars.len() > MAX_BARS
        || contexts.len() > MAX_CUTS
        || frame(plan.end_frame()).ok()? != bars.last()?.end
    {
        return None;
    }

    let mut groups = contexts.chunk_by(|a, b| a.occurrence == b.occurrence);
    let mut result = Vec::with_capacity(bars.len());
    for ((occurrence, start), bar) in occurrences.zip(bars) {
        let group = groups.next()?;
        let first = group.first()?;
        if first.occurrence != occurrence
            || first.at != start
            || frame(first.frame).ok()? != bar.start
        {
            return None;
        }
        let meter = first.meter.map(|meter| Meter {
            beats: meter.numerator(),
            unit: meter.denominator(),
        });
        let mut cuts: Vec<(u32, String)> = Vec::with_capacity(group.len());
        for cut in group {
            let at = frame(cut.frame).ok()?;
            if at >= bar.end || cuts.last().is_some_and(|(previous, _)| at <= *previous) {
                return None;
            }
            cuts.push((at, cut.tempo.quarters_per_minute().to_string()));
        }
        result.push(BarContext { meter, cuts });
    }
    groups.next().is_none().then_some(result)
}
