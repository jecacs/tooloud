//! Required quarter beats on the exact performance clock.

use std::ops::RangeInclusive;

use librecompose_project_core::{
    LocalOffset, PerformancePosition, Rational, TimeSignature, Timeline,
};

use super::timing::{Display, LoopClock, Timing, minimum_width};
use super::{Bar, CallError, frame};

pub(super) type Row<T> = [T; 4];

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
    let meter = TimeSignature::COMMON_TIME;
    let quarter_offsets = [0, 1, 2, 3].map(|beat| {
        LocalOffset::new(Rational::new(beat, 1).expect("valid whole quarter")).expect("nonnegative")
    });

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
        if measure.is_pickup()
            || measure.time_signature() != Some(meter)
            || measure.actual_length() != meter.nominal_length()
        {
            return Err(CallError::new(
                "previewClickMeter",
                format!(
                    "Bar {} needs an explicit, full 4/4 measure for practice clicks. Choose another start or range.",
                    bar.number
                ),
            ));
        }
        let mut positions = [start; 5];
        for (position, offset) in positions.iter_mut().zip(quarter_offsets) {
            *position = timeline
                .position(occurrence, offset)
                .ok_or_else(|| click_timing(bar.number))?;
        }
        positions[4] = display.positions[index + 1];
        let (row, phase) = row(display.timing, clock, bar, positions)?;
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

fn row(
    timing: &Timing<'_>,
    clock: Option<&LoopClock>,
    bar: &Bar,
    positions: [PerformancePosition; 5],
) -> Result<(Row<u32>, Row<u64>), CallError> {
    let error = || click_timing(bar.number);
    let mut frames = [0; 5];
    let mut tokens = [0; 5];
    let mut previous = None;

    for ((frame_at, token), at) in frames.iter_mut().zip(&mut tokens).zip(positions) {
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

    let [first, second, third, fourth, end] = frames;
    if first != bar.start
        || end != bar.end
        || frames
            .windows(2)
            .any(|pair| pair[1].saturating_sub(pair[0]) < 2)
    {
        return Err(error());
    }
    let [a, b, c, d, _] = tokens;
    Ok(([first, second, third, fourth], [a, b, c, d]))
}

fn click_timing(bar: usize) -> CallError {
    CallError::new(
        "previewClickTiming",
        format!(
            "Practice clicks in bar {bar} need at least two output frames per beat on every pass. Choose a slower speed or another range."
        ),
    )
}
