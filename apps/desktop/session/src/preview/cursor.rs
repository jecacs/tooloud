//! Optional display anchors on the MIDI preview's absolute frame axis.

use std::collections::{BTreeSet, HashMap};

use librecompose_playback_plan::{Context, ScorePlan};
use librecompose_project_core::{LocalOffset, MeasureId, OutputFrame, Project, Rational};

use super::timing::{Display, PhaseGroups};
use crate::page::visit_spaces;

pub(super) const MAX_PAIRS: usize = 32_768;
const MAX_WORK: usize = 262_144;

type Anchor = (String, u32, f64);
pub(super) type Cursor = Vec<Vec<Anchor>>;

pub(super) fn build(
    project: &Project,
    plan: &ScorePlan,
    display: &Display<'_>,
) -> Option<(Cursor, PhaseGroups)> {
    let bars = display.bars;
    let timeline = project.timeline();
    if bars.len() != timeline.occurrences().len() {
        return None;
    }
    let mut pairs_left = MAX_PAIRS.checked_sub(2 * bars.len())?;
    let written = written_bars(project, &mut pairs_left)?;
    let mut contexts = plan
        .contexts()
        .chunk_by(|a, b| a.occurrence == b.occurrence);
    let mut cursor = Vec::with_capacity(bars.len());
    let mut sidecar = Vec::new();
    for (index, (occurrence, start)) in timeline.occurrences().enumerate() {
        let cuts = contexts.next()?;
        let first = cuts.first()?;
        if first.occurrence != occurrence || first.at != start {
            return None;
        }
        let written_bar = written.get(&occurrence.measure())?;
        let anchors = occurrence_anchors(written_bar, cuts, &mut pairs_left)?;
        let bar = &bars[index];
        let mut projection = display.group(index);
        let mut group = Vec::with_capacity(anchors.len());
        for (offset, source, fraction) in anchors {
            let at = if offset == written_bar.length {
                display.positions[index + 1]
            } else {
                timeline.position(occurrence, LocalOffset::new(offset).ok()?)?
            };
            let frame = projection.edge(at, source)?;
            if group
                .last()
                .is_some_and(|(_, last_frame, _)| *last_frame >= frame)
            {
                return None;
            }
            group.push((offset.to_string(), frame, fraction));
        }
        if group.first()?.1 != bar.start || group.last()?.1 != bar.end {
            return None;
        }
        projection.finish(&mut sidecar);
        cursor.push(group);
    }
    contexts.next().is_none().then_some((cursor, sidecar))
}

struct WrittenBar {
    length: Rational,
    passes: usize,
    offsets: BTreeSet<Rational>,
}

impl WrittenBar {
    fn add(&mut self, offset: Rational, pairs_left: &mut usize) -> Option<()> {
        if !self.offsets.contains(&offset) {
            spend(pairs_left, self.passes)?;
            self.offsets.insert(offset);
        }
        Some(())
    }

    fn gap(
        &mut self,
        start: Rational,
        end: Rational,
        work_left: &mut usize,
        pairs_left: &mut usize,
    ) -> Option<()> {
        if start < end {
            spend(work_left, 1)?;
            visit_spaces(start, end, |onset, _, _| {
                spend(work_left, 1)?;
                self.add(onset, pairs_left)
            })?;
        }
        Some(())
    }
}

fn written_bars(
    project: &Project,
    pairs_left: &mut usize,
) -> Option<HashMap<MeasureId, WrittenBar>> {
    let timeline = project.timeline();
    let mut work_left = MAX_WORK.checked_sub(timeline.measures().len())?;
    let mut written = HashMap::new();
    for measure in timeline.measures() {
        let passes = timeline.occurrences_of(measure.id()).len();
        if passes != 0 {
            let length = measure.actual_length().value();
            written.insert(
                measure.id(),
                WrittenBar {
                    length,
                    passes,
                    offsets: BTreeSet::from([Rational::ZERO, length]),
                },
            );
        }
    }
    let voices = project
        .score()?
        .parts()
        .iter()
        .flat_map(|part| part.staves())
        .flat_map(|staff| staff.voices());
    for voice in voices {
        let events = voice.events();
        spend(&mut work_left, events.len() + written.len())?;
        // A validated voice lists each written bar's events in one ordered run.
        let by_measure: HashMap<_, _> = events
            .chunk_by(|a, b| a.position().measure() == b.position().measure())
            .map(|cells| (cells[0].position().measure(), cells))
            .filter(|(measure, _)| written.contains_key(measure))
            .collect();

        for (measure, bar) in &mut written {
            let mut from = Rational::ZERO;
            let events = by_measure.get(measure).copied().unwrap_or_default();
            for event in events {
                let onset = event.position().offset().value();
                bar.gap(from, onset, &mut work_left, pairs_left)?;
                bar.add(onset, pairs_left)?;
                from = event.end().value();
            }
            bar.gap(from, bar.length, &mut work_left, pairs_left)?;
        }
    }
    Some(written)
}

fn occurrence_anchors(
    written: &WrittenBar,
    cuts: &[Context],
    pairs_left: &mut usize,
) -> Option<Vec<(Rational, Option<OutputFrame>, f64)>> {
    let start = cuts.first()?.at.quarters();
    let minus_start = Rational::new(start.numerator().checked_neg()?, start.denominator()).ok()?;
    let written_count = written.offsets.len();
    let mut anchors: Vec<_> = written
        .offsets
        .iter()
        .map(|&offset| (offset, None))
        .collect();
    for cut in cuts {
        let offset = cut.at.quarters().checked_add(minus_start)?;
        if !(Rational::ZERO..written.length).contains(&offset) {
            return None;
        }
        let at = Some(cut.frame);
        match anchors[..written_count].binary_search_by_key(&offset, |&(offset, _)| offset) {
            Ok(index) => anchors[index].1 = at,
            Err(_) => {
                spend(pairs_left, 1)?;
                anchors.push((offset, at));
            }
        }
    }
    anchors.sort_unstable_by_key(|&(offset, _)| offset);

    let mut previous = None;
    anchors
        .into_iter()
        .map(|(offset, at)| {
            // The floating-point value is only a drawing coordinate. Frame
            // placement uses the exact local offset.
            let fraction = display_fraction(offset, written.length);
            if !(0.0..=1.0).contains(&fraction) || previous.is_some_and(|last| last >= fraction) {
                return None;
            }
            previous = Some(fraction);
            Some((offset, at, fraction))
        })
        .collect()
}

fn display_fraction(offset: Rational, length: Rational) -> f64 {
    let numerator = i128::from(offset.numerator()) * i128::from(length.denominator());
    let denominator = i128::from(length.numerator()) * i128::from(offset.denominator());
    numerator as f64 / denominator as f64
}

fn spend(remaining: &mut usize, amount: usize) -> Option<()> {
    *remaining = remaining.checked_sub(amount)?;
    Some(())
}
