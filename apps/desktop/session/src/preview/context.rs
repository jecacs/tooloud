//! Optional meter and exact quarter rate on the preview's performed frame axis.

use librecompose_playback_plan::ScorePlan;
use librecompose_project_core::{TempoMap, Timeline};
use serde::Serialize;

use super::MAX_BARS;
use super::timing::{Display, PhaseGroups};
use crate::protocol::Meter;

pub(super) const MAX_CUTS: usize = MAX_BARS + TempoMap::MAX_CHANGES;

#[derive(Debug, Serialize)]
pub(super) struct BarContext {
    meter: Option<Meter>,
    cuts: Vec<(u32, String)>,
}

pub(super) fn build(
    timeline: &Timeline,
    plan: &ScorePlan,
    display: &Display<'_>,
) -> Option<(Vec<BarContext>, PhaseGroups)> {
    let bars = display.bars;
    let occurrences = timeline.occurrences();
    let contexts = plan.contexts();
    if bars.len() != occurrences.len() || bars.len() > MAX_BARS || contexts.len() > MAX_CUTS {
        return None;
    }

    let mut groups = contexts.chunk_by(|a, b| a.occurrence == b.occurrence);
    let mut result = Vec::with_capacity(bars.len());
    let mut sidecar = Vec::new();
    for (index, ((occurrence, start), bar)) in occurrences.zip(bars).enumerate() {
        let group = groups.next()?;
        let first = group.first()?;
        if first.occurrence != occurrence || first.at != start {
            return None;
        }
        let meter = first.meter.map(|meter| Meter {
            beats: meter.numerator(),
            unit: meter.denominator(),
        });
        let mut cuts: Vec<(u32, String)> = Vec::with_capacity(group.len());
        let mut projection = display.group(index);
        for cut in group {
            let at = projection.edge(cut.at, Some(cut.frame))?;
            if at >= bar.end || cuts.last().is_some_and(|(previous, _)| at <= *previous) {
                return None;
            }
            cuts.push((at, cut.tempo.quarters_per_minute().to_string()));
        }
        if cuts.first()?.0 != bar.start {
            return None;
        }
        projection.exclusive_end(display.positions[index + 1])?;
        projection.finish(&mut sidecar);
        result.push(BarContext { meter, cuts });
    }
    groups.next().is_none().then_some((result, sidecar))
}
