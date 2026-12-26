//! Optional display anchors on the MIDI preview's absolute frame axis.

use std::collections::{BTreeSet, HashMap};

use librecompose_playback_plan::{Context, ScorePlan};
use librecompose_project_core::{
    LocalOffset, MeasureId, Occurrence, Project, Rational, SampleRate, Timeline,
};

use super::{Bar, frame};
use crate::page::visit_spaces;

const MAX_PAIRS: usize = 32_768;
const MAX_WORK: usize = 262_144;

type Anchor = (String, u32, f64);
pub(super) type Cursor = Vec<Vec<Anchor>>;

pub(super) fn build(
    project: &Project,
    plan: &ScorePlan,
    rate: SampleRate,
    bars: &[Bar],
) -> Option<Cursor> {
    let timeline = project.timeline();
    if bars.len() != timeline.occurrences().len()
        || frame(plan.end_frame()).ok()? != bars.last()?.end
    {
        return None;
    }
    let mut pairs_left = MAX_PAIRS.checked_sub(2 * bars.len())?;
    let written = written_bars(project, &mut pairs_left)?;
    let mut contexts = plan
        .contexts()
        .chunk_by(|a, b| a.occurrence == b.occurrence);
    let mut cursor = Vec::with_capacity(bars.len());
    for ((occurrence, start), bar) in timeline.occurrences().zip(bars) {
        let cuts = contexts.next()?;
        let first = cuts.first()?;
        if first.occurrence != occurrence
            || first.at != start
            || frame(first.frame).ok()? != bar.start
        {
            return None;
        }
        cursor.push(occurrence_anchors(
            timeline,
            rate,
            occurrence,
            bar,
            written.get(&occurrence.measure())?,
            cuts,
            &mut pairs_left,
        )?);
    }
    contexts.next().is_none().then_some(cursor)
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
    timeline: &Timeline,
    rate: SampleRate,
    occurrence: Occurrence,
    bar: &Bar,
    written: &WrittenBar,
    cuts: &[Context],
    pairs_left: &mut usize,
) -> Option<Vec<Anchor>> {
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
        let at = Some(frame(cut.frame).ok()?);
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
            let at = match at {
                Some(at) => at,
                None if offset == written.length => bar.end,
                None => frame_at(timeline, rate, occurrence, offset)?,
            };
            // Convert only the drawing coordinate, after exact frame placement.
            let fraction = display_fraction(offset, written.length);
            if !(0.0..=1.0).contains(&fraction)
                || previous.is_some_and(|(last_offset, last_frame, last_fraction)| {
                    last_offset >= offset || last_frame >= at || last_fraction >= fraction
                })
            {
                return None;
            }
            previous = Some((offset, at, fraction));
            Some((offset.to_string(), at, fraction))
        })
        .collect()
}

fn display_fraction(offset: Rational, length: Rational) -> f64 {
    let numerator = i128::from(offset.numerator()) * i128::from(length.denominator());
    let denominator = i128::from(length.numerator()) * i128::from(offset.denominator());
    numerator as f64 / denominator as f64
}

fn frame_at(
    timeline: &Timeline,
    rate: SampleRate,
    occurrence: Occurrence,
    offset: Rational,
) -> Option<u32> {
    let offset = LocalOffset::new(offset).ok()?;
    let position = timeline.position(occurrence, offset)?;
    frame(timeline.tempo().frame(position, rate).ok()?).ok()
}

fn spend(remaining: &mut usize, amount: usize) -> Option<()> {
    *remaining = remaining.checked_sub(amount)?;
    Some(())
}
