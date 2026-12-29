//! Required practice pulses on the exact performance clock.

use std::ops::RangeInclusive;

use librecompose_project_core::{LocalOffset, Measure, PerformancePosition, Rational, Timeline};
use serde::Serialize;

use super::timing::{Display, LoopClock, Timing, minimum_width};
use super::{Bar, CallError, frame};

/// The pulse starts of one supported full bar.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(super) enum Row<T> {
    Two([T; 2]),
    Three([T; 3]),
    Four([T; 4]),
}

impl<T: Copy> Row<T> {
    /// Drops the exclusive end that follows the pulse starts.
    fn starts(edges: &[T]) -> Option<Self> {
        match *edges {
            [a, b, _] => Some(Self::Two([a, b])),
            [a, b, c, _] => Some(Self::Three([a, b, c])),
            [a, b, c, d, _] => Some(Self::Four([a, b, c, d])),
            _ => None,
        }
    }

    pub(super) fn count(&self) -> u8 {
        match self {
            Self::Two(_) => 2,
            Self::Three(_) => 3,
            Self::Four(_) => 4,
        }
    }
}

pub(super) struct Grid {
    pub(super) frames: Vec<Row<u32>>,
    pub(super) tokens: Option<Vec<Row<u64>>>,
}

pub(super) fn project(
    timeline: &Timeline,
    display: &Display<'_>,
    range: RangeInclusive<usize>,
    clock: Option<&LoopClock>,
) -> Result<Grid, CallError> {
    let count = range.clone().count();
    let mut frames = Vec::with_capacity(count);
    let mut tokens = clock.map(|_| Vec::with_capacity(count));

    for (index, (occurrence, start)) in range
        .clone()
        .zip(timeline.occurrences().skip(*range.start()))
    {
        let bar = &display.bars[index];
        // Written bar numbers were resolved from these measures when the
        // performed bars were built. Indexing avoids a scan for each repeat.
        let measure = &timeline.measures()[bar.number - 1];
        if measure.id() != occurrence.measure() || start != display.positions[index] {
            return Err(click_timing(bar.number));
        }
        let offsets = pulse_offsets(measure).ok_or_else(|| {
            CallError::new(
                "previewClickMeter",
                format!(
                    "Bar {} needs an explicit, full 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8 measure for practice clicks. Choose another start or range.",
                    bar.number
                ),
            )
        })?;
        let beats = offsets.len();
        let mut positions = [start; 5];
        for (position, &(numerator, denominator)) in positions[..beats].iter_mut().zip(offsets) {
            let offset = LocalOffset::new(
                Rational::new(numerator, denominator).expect("valid fraction of a quarter"),
            )
            .expect("nonnegative pulse start");
            *position = timeline
                .position(occurrence, offset)
                .ok_or_else(|| click_timing(bar.number))?;
        }
        positions[beats] = display.positions[index + 1];
        let (row, phase) = row(display.timing, clock, bar, &positions[..=beats])?;
        frames.push(row);
        if let Some(tokens) = tokens.as_mut() {
            tokens.push(phase);
        }
    }
    if frames.len() != count {
        return Err(click_timing(display.bars[*range.start()].number));
    }
    Ok(Grid { frames, tokens })
}

/// Selects exact local quarter offsets by the written meter of a full bar.
fn pulse_offsets(measure: &Measure) -> Option<&'static [(i64, u64)]> {
    const QUARTERS: [(i64, u64); 4] = [(0, 1), (1, 1), (2, 1), (3, 1)];
    const DOTTED_QUARTERS: [(i64, u64); 4] = [(0, 1), (3, 2), (3, 1), (9, 2)];
    let meter = measure.time_signature()?;
    if measure.is_pickup() || measure.actual_length() != meter.nominal_length() {
        return None;
    }
    match (meter.numerator(), meter.denominator()) {
        (2, 4) => Some(&QUARTERS[..2]),
        (3, 4) => Some(&QUARTERS[..3]),
        (4, 4) => Some(&QUARTERS),
        (6, 8) => Some(&DOTTED_QUARTERS[..2]),
        (9, 8) => Some(&DOTTED_QUARTERS[..3]),
        (12, 8) => Some(&DOTTED_QUARTERS),
        _ => None,
    }
}

fn row(
    timing: &Timing<'_>,
    clock: Option<&LoopClock>,
    bar: &Bar,
    positions: &[PerformancePosition],
) -> Result<(Row<u32>, Row<u64>), CallError> {
    let error = || click_timing(bar.number);
    let mut frames = [0; 5];
    let mut tokens = [0; 5];
    let mut previous = None;

    for ((frame_at, token), &at) in frames.iter_mut().zip(&mut tokens).zip(positions) {
        *frame_at = if let Some(clock) = clock {
            let point = timing.point(&clock.frames, at).map_err(|_| error())?;
            if previous
                .as_ref()
                .is_some_and(|earlier| minimum_width(earlier, &point) < 2)
            {
                return Err(error());
            }
            *token = point.offset();
            let frame = frame(point.frame()).map_err(|_| error())?;
            previous = Some(point);
            frame
        } else {
            timing.at(at).map_err(|_| error())?
        };
    }

    let frames = &frames[..positions.len()];
    if frames.first() != Some(&bar.start)
        || frames.last() != Some(&bar.end)
        || frames
            .windows(2)
            .any(|pair| pair[1].saturating_sub(pair[0]) < 2)
    {
        return Err(error());
    }
    Row::starts(frames)
        .zip(Row::starts(&tokens[..positions.len()]))
        .ok_or_else(error)
}

fn click_timing(bar: usize) -> CallError {
    CallError::new(
        "previewClickTiming",
        format!(
            "Practice clicks in bar {bar} need at least two output frames per beat on every pass. Choose a slower speed or another range."
        ),
    )
}
