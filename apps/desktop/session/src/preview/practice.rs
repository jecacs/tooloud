//! Resolves a captured practice range and admits its recurring sound.

use std::cmp::{Ordering, max_by, min_by};

use librecompose_playback_plan::Hold as PlannedHold;
use librecompose_project_core::{PerformancePosition, RecurringFrames, RecurringPoint, Timeline};
use serde::{Deserialize, Deserializer, Serialize, de};

use super::beats;
use super::timing::{Display, LoopClock, PhaseGroups, Timing, minimum_width, order};
use super::{Bar, CallError, Hold, MAX_VOICES, frame, limit, timing};

pub(super) const MAX_BAR_NUMBER: usize = 65_536;
pub(super) const MAX_LOOP_BARS: usize = 64;

/// An explicitly present, complete practice request.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PracticeRequest {
    percent: u8,
    start_bar: usize,
    // Calling Option's deserializer explicitly keeps null distinct from a
    // missing field, which Serde would otherwise also deserialize as None.
    #[serde(deserialize_with = "Option::deserialize")]
    through_bar: Option<usize>,
    #[serde(
        default,
        deserialize_with = "present_click",
        skip_serializing_if = "Option::is_none"
    )]
    click: Option<Click>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Click {
    CountIn,
    Metronome,
    Both,
}

fn present_click<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Click>, D::Error> {
    // Default only when absent. In particular, serde's unit enum form also
    // accepts an externally tagged object, which is not part of this wire.
    match String::deserialize(deserializer)?.as_str() {
        "countIn" => Ok(Some(Click::CountIn)),
        "metronome" => Ok(Some(Click::Metronome)),
        "both" => Ok(Some(Click::Both)),
        _ => Err(de::Error::custom(
            "Choose countIn, metronome or both for practice.click.",
        )),
    }
}

impl PracticeRequest {
    pub(super) fn percent(self) -> u8 {
        self.percent
    }

    pub(super) fn validate(self) -> Result<(), CallError> {
        if !matches!(self.percent, 25 | 50 | 60 | 70 | 80 | 90 | 100) {
            return Err(CallError::new(
                "previewPractice",
                "Choose an available MIDI preview speed.",
            ));
        }
        if !(1..=MAX_BAR_NUMBER).contains(&self.start_bar)
            || self
                .through_bar
                .is_some_and(|bar| !(1..=MAX_BAR_NUMBER).contains(&bar))
        {
            return Err(CallError::new(
                "previewPractice",
                "MIDI preview requires valid written bar numbers.",
            ));
        }
        Ok(())
    }
}

pub(super) fn present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<PracticeRequest>, D::Error> {
    struct PracticeObject;

    impl<'de> de::Visitor<'de> for PracticeObject {
        type Value = PracticeRequest;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a practice object")
        }

        fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            PracticeRequest::deserialize(de::value::MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(PracticeObject).map(Some)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Practice {
    #[serde(flatten)]
    request: PracticeRequest,
    first: usize,
    last: usize,
    peak: usize,
    mode: Mode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) phase: Option<Phase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    beats: Option<Vec<beats::Row<u32>>>,
    /// Beats in each emitted row. Omitted while every row has four.
    #[serde(skip_serializing_if = "Option::is_none")]
    beat_counts: Option<Vec<u8>>,
}

impl Practice {
    pub(super) fn project_beats(
        &mut self,
        timeline: &Timeline,
        display: &Display<'_>,
    ) -> Result<(), CallError> {
        let Some(click) = self.request.click else {
            return Ok(());
        };
        let running = matches!(click, Click::Metronome | Click::Both);
        if running && matches!(self.mode, Mode::Compatibility) {
            return Err(CallError::new(
                "previewClickCompatibility",
                "The metronome needs exact loop timing. Choose another loop or use Count-in only.",
            ));
        }
        // Keep the existing whole-score and exact loop peak. A running click
        // uses the remaining voice even if the selected loop is sparse.
        if running && self.peak >= MAX_VOICES {
            return Err(CallError::new(
                "previewClickVoices",
                "The metronome needs one of the 64 preview voices. Use Count-in only or reduce simultaneous notes.",
            ));
        }
        let last = if running { self.last } else { self.first };
        let clock = if running && matches!(self.mode, Mode::Fractional) {
            Some(display.clock.ok_or_else(timing)?)
        } else {
            None
        };
        let grid = beats::project(timeline, display, self.first..=last, clock)?;
        let counts: Vec<_> = grid.frames.iter().map(beats::Row::count).collect();
        self.beat_counts = counts.iter().any(|&count| count != 4).then_some(counts);
        self.beats = Some(grid.frames);
        if let Some(tokens) = grid.tokens {
            self.phase.as_mut().ok_or_else(timing)?.beats = Some(tokens);
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    Integral,
    Fractional,
    Compatibility,
}

#[derive(Debug, Serialize)]
pub(super) struct Phase {
    whole: u64,
    increment: u64,
    denominator: u64,
    bars: Vec<u64>,
    holds: Vec<[u64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    beats: Option<Vec<beats::Row<u64>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) context: Option<PhaseGroups>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cursor: Option<PhaseGroups>,
}

pub(super) struct Input<'a> {
    pub(super) timing: &'a Timing<'a>,
    pub(super) positions: &'a [PerformancePosition],
    pub(super) bars: &'a [Bar],
    pub(super) planned: &'a [PlannedHold],
    pub(super) holds: &'a [Hold],
    pub(super) stroke_frames: u32,
    pub(super) peak: usize,
}

pub(super) fn project(
    request: PracticeRequest,
    input: Input<'_>,
) -> Result<(Practice, Option<LoopClock>), CallError> {
    let first = input
        .bars
        .iter()
        .position(|bar| bar.number == request.start_bar)
        .ok_or_else(|| CallError::new("previewBar", "This bar has no performed occurrence."))?;
    let last = match request.through_bar {
        Some(through) => loop_end(request.start_bar, through, &input.bars[first..])? + first,
        None => input.bars.len() - 1,
    };
    let looping = request.through_bar.is_some();
    let from = input.bars[first].start;
    let to = input.bars[last].end;
    check_rounded_clip(input.holds, from, to, looping, last == first)?;

    let mut practice = Practice {
        request,
        first,
        last,
        peak: input.peak,
        mode: Mode::Integral,
        phase: None,
        beats: None,
        beat_counts: None,
    };
    if !looping {
        return Ok((practice, None));
    }

    let positions = &input.positions[first..=last + 1];
    let clock = input
        .timing
        .recurring(positions[0], positions[positions.len() - 1])?;
    if clock.period().1 == 0 {
        return Ok((practice, None));
    }

    match fractional(&input, &clock, positions, from, to)? {
        Ok((phase, peak)) => {
            practice.peak = practice.peak.max(peak);
            practice.mode = Mode::Fractional;
            practice.phase = Some(phase);
            Ok((
                practice,
                Some(LoopClock {
                    first,
                    last,
                    frames: clock,
                }),
            ))
        }
        // Pitch expressions and connections require exact timing on every pass.
        Err(_)
            if request.percent == 100
                && !input
                    .holds
                    .iter()
                    .any(|hold| hold.has_expression() || hold.transition.is_some()) =>
        {
            practice.mode = Mode::Compatibility;
            Ok((practice, None))
        }
        Err(failure) => Err(failure),
    }
}

fn loop_end(start: usize, through: usize, bars: &[Bar]) -> Result<usize, CallError> {
    let offset = through
        .checked_sub(start)
        .filter(|&offset| offset < MAX_LOOP_BARS)
        .ok_or_else(|| {
            CallError::new(
                "previewLoop",
                format!("Select between 1 and {MAX_LOOP_BARS} bars to loop."),
            )
        })?;
    if bars.get(..=offset).is_none_or(|bars| {
        bars.iter()
            .zip(start..=through)
            .any(|(bar, number)| bar.number != number)
    }) {
        return Err(CallError::new(
            "previewLoop",
            format!(
                "Bars {start}–{through} are not consecutive from the first performed bar {start}."
            ),
        ));
    }
    Ok(offset)
}

fn check_rounded_clip(
    holds: &[Hold],
    from: u32,
    to: u32,
    looping: bool,
    single_bar: bool,
) -> Result<(), CallError> {
    let mut audible = false;
    for hold in holds {
        let start = hold.start.max(from);
        let end = hold.end.min(to);
        if start < end {
            if end - start == 1 {
                return Err(short_hold());
            }
            audible = true;
        }
    }
    if looping && !audible {
        return Err(CallError::new(
            "previewSilentLoop",
            if single_bar {
                "This bar has no sounding notes to loop."
            } else {
                "These bars have no sounding notes to loop."
            },
        ));
    }
    Ok(())
}

fn short_hold() -> CallError {
    CallError::new(
        "previewShortHold",
        "MIDI preview cannot play a note that lasts only one output frame.",
    )
}

/// Required phase safety is separate from representability. Only a genuine
/// safety failure can retain the original rounded clip at the original rate.
fn fractional(
    input: &Input<'_>,
    clock: &RecurringFrames,
    positions: &[PerformancePosition],
    from: u32,
    to: u32,
) -> Result<Result<(Phase, usize), CallError>, CallError> {
    let boundaries = positions
        .iter()
        .map(|&at| input.timing.point(clock, at))
        .collect::<Result<Vec<_>, _>>()?;
    if boundaries
        .windows(2)
        .any(|pair| minimum_width(&pair[0], &pair[1]) < 1)
    {
        return Ok(Err(CallError::new(
            "previewLoopTiming",
            "A bar in this loop would disappear on a later pass at this speed.",
        )));
    }
    let first = &boundaries[0];
    let last = &boundaries[boundaries.len() - 1];
    if frame(first.frame())? != from || frame(last.frame())? != to {
        return Err(timing());
    }

    let points = input
        .planned
        .iter()
        .zip(input.holds)
        .map(|(planned, hold)| {
            // Equality at a boundary still needs the actual phase, even when the
            // exact intersection is empty.
            if hold.end < from || hold.start > to {
                return Ok(None);
            }
            let start = input.timing.point(clock, planned.start)?;
            let mut end = input.timing.point(clock, planned.end)?;
            if hold.dead {
                end = min_by(
                    start
                        .clone()
                        .checked_shift(i64::from(input.stroke_frames))
                        .map_err(|_| timing())?,
                    end,
                    order,
                );
            }
            if frame(start.frame())? != hold.start || frame(end.frame())? != hold.end {
                return Err(timing());
            }
            Ok(Some((start, end)))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut sounding = Vec::new();
    for (start, end) in points.iter().flatten() {
        let start = max_by(start, first, |a, b| order(a, b));
        let end = min_by(end, last, |a, b| order(a, b));
        if order(start, end) == Ordering::Less {
            if minimum_width(start, end) < 2 {
                return Ok(Err(short_hold()));
            }
            sounding.push((start, end));
        }
    }

    let peak = exact_peak(&sounding);
    if peak > MAX_VOICES {
        return Ok(Err(limit("64 simultaneous voices")));
    }
    let (whole, increment, denominator) = clock.period();
    // A surviving span at least two frames wide on every pass establishes
    // this lower bound. Keep the wire precondition explicit.
    if peak == 0 || whole < 2 {
        return Err(timing());
    }
    Ok(Ok((
        Phase {
            whole,
            increment,
            denominator,
            bars: boundaries.iter().map(RecurringPoint::offset).collect(),
            holds: points
                .iter()
                .map(|hold| {
                    hold.as_ref()
                        .map_or([0, 0], |(start, end)| [start.offset(), end.offset()])
                })
                .collect(),
            beats: None,
            context: None,
            cursor: None,
        },
        peak,
    )))
}

fn exact_peak(holds: &[(&RecurringPoint<'_>, &RecurringPoint<'_>)]) -> usize {
    let mut ends: Vec<_> = holds.iter().map(|&(_, end)| end).collect();
    ends.sort_unstable_by(|a, b| order(a, b));
    let mut peak = 0;
    let mut released = 0;
    // The score compiler places attacks in exact ascending order. Clipping
    // all earlier attacks to the same loop boundary preserves that order.
    for (index, &(start, _)) in holds.iter().enumerate() {
        while ends
            .get(released)
            .is_some_and(|end| order(end, start) != Ordering::Greater)
        {
            released += 1;
        }
        peak = peak.max(index + 1 - released);
    }
    peak
}
